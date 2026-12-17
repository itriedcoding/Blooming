import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { LifeBuoy, MessageSquareText, Pencil, Send, Trash2, UserPlus } from "lucide-react";
import { toast } from "sonner";
import { ApiError } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/utils";
import {
  adminSupportApi,
  ticketPriorityTone,
  ticketStatusTone,
  type CannedResponse,
  type Ticket,
} from "@/lib/features/support";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Textarea } from "@/components/ui/textarea";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import {
  ConfirmDialog,
  EmptyState,
  ErrorNotice,
  LoadingTable,
  PageHeader,
  Pagination,
  SearchField,
} from "@/components/common";

function message(error: unknown): string {
  return error instanceof ApiError ? error.message : "The ticket request failed.";
}

const statuses = ["open", "pending", "resolved", "closed"] as const;
const priorities = ["low", "normal", "high", "urgent"] as const;

export default function AdminSupportPage() {
  const queryClient = useQueryClient();
  const [page, setPage] = useState(1);
  const [status, setStatus] = useState("all");
  const [priority, setPriority] = useState("all");
  const [search, setSearch] = useState("");
  const [selected, setSelected] = useState<Ticket | null>(null);
  const [reply, setReply] = useState("");
  const [replyStatus, setReplyStatus] = useState("none");
  const [cannedOpen, setCannedOpen] = useState(false);
  const [cannedDraft, setCannedDraft] = useState<{ id?: string; title: string; body: string }>({
    title: "",
    body: "",
  });
  const [cannedPick, setCannedPick] = useState("none");

  const tickets = useQuery({
    queryKey: ["admin-tickets", page, status, priority, search],
    queryFn: () =>
      adminSupportApi.tickets({
        page,
        per_page: 25,
        status: status === "all" ? undefined : status,
        priority: priority === "all" ? undefined : priority,
        search: search.trim() || undefined,
      }),
  });

  const detail = useQuery({
    queryKey: ["admin-ticket", selected?.uuid],
    queryFn: () => adminSupportApi.ticket(selected!.uuid),
    enabled: selected !== null,
  });

  const canned = useQuery({
    queryKey: ["admin-canned-responses"],
    queryFn: async () => (await adminSupportApi.cannedResponses()).data,
    enabled: cannedOpen || selected !== null,
  });

  const saveCanned = useMutation({
    mutationFn: (draft: { id?: string; title: string; body: string }) =>
      draft.id
        ? adminSupportApi.updateCannedResponse(draft.id, {
            title: draft.title.trim(),
            body: draft.body.trim(),
          })
        : adminSupportApi.createCannedResponse({
            title: draft.title.trim(),
            body: draft.body.trim(),
          }),
    onSuccess: (_result, draft) => {
      toast.success(draft.id ? "Canned reply updated" : "Canned reply created");
      setCannedDraft({ title: "", body: "" });
      void queryClient.invalidateQueries({ queryKey: ["admin-canned-responses"] });
    },
    onError: (error) => toast.error(message(error)),
  });

  const removeCanned = useMutation({
    mutationFn: (id: string) => adminSupportApi.deleteCannedResponse(id),
    onSuccess: (_result, id) => {
      toast.success("Canned reply deleted");
      setCannedDraft((current) => (current.id === id ? { title: "", body: "" } : current));
      void queryClient.invalidateQueries({ queryKey: ["admin-canned-responses"] });
    },
    onError: (error) => toast.error(message(error)),
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["admin-tickets"] });
    if (selected) void queryClient.invalidateQueries({ queryKey: ["admin-ticket", selected.uuid] });
  };

  const update = useMutation({
    mutationFn: (body: { status?: string; priority?: string; assigned_to?: string }) =>
      adminSupportApi.update(selected!.uuid, body),
    onSuccess: (result) => {
      setSelected(result.data);
      toast.success("Ticket updated");
      invalidate();
    },
    onError: (error) => toast.error(message(error)),
  });

  const sendReply = useMutation({
    mutationFn: () =>
      adminSupportApi.reply(
        selected!.uuid,
        reply.trim(),
        replyStatus === "none" ? undefined : replyStatus,
      ),
    onSuccess: () => {
      setReply("");
      setReplyStatus("none");
      toast.success("Reply sent");
      invalidate();
    },
    onError: (error) => toast.error(message(error)),
  });

  const remove = useMutation({
    mutationFn: () => adminSupportApi.remove(selected!.uuid),
    onSuccess: () => {
      toast.success("Ticket deleted");
      setSelected(null);
      invalidate();
    },
    onError: (error) => toast.error(message(error)),
  });

  const list = tickets.data?.data ?? [];
  const meta = tickets.data?.meta;
  const thread = detail.data?.data;
  const cannedList: CannedResponse[] = canned.data ?? [];

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Support tickets"
        description="Every ticket opened by a panel user, with the full reply history and assignment."
        actions={
          <Button
            variant="secondary"
            size="sm"
            onClick={() => {
              setCannedDraft({ title: "", body: "" });
              setCannedOpen(true);
            }}
          >
            <MessageSquareText className="h-3.5 w-3.5" /> Canned replies
          </Button>
        }
      />

      <Card>
        <div className="flex flex-col gap-2 border-b border-neutral-900 p-3 sm:flex-row sm:items-center">
          <SearchField
            value={search}
            onChange={(value) => {
              setSearch(value);
              setPage(1);
            }}
            placeholder="Search subject, username or email…"
            className="w-full sm:max-w-sm"
          />
          <Select
            value={status}
            onValueChange={(value) => {
              setStatus(value);
              setPage(1);
            }}
          >
            <SelectTrigger className="h-8 w-full text-xs sm:w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">All statuses</SelectItem>
              {statuses.map((value) => (
                <SelectItem key={value} value={value}>
                  {value.charAt(0).toUpperCase() + value.slice(1)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Select
            value={priority}
            onValueChange={(value) => {
              setPriority(value);
              setPage(1);
            }}
          >
            <SelectTrigger className="h-8 w-full text-xs sm:w-36">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">All priorities</SelectItem>
              {priorities.map((value) => (
                <SelectItem key={value} value={value}>
                  {value.charAt(0).toUpperCase() + value.slice(1)}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>

        {tickets.isLoading ? (
          <LoadingTable rows={8} columns={5} />
        ) : tickets.isError ? (
          <div className="p-3">
            <ErrorNotice message={message(tickets.error)} />
          </div>
        ) : list.length === 0 ? (
          <EmptyState
            icon={<LifeBuoy className="h-7 w-7" />}
            title="No tickets match these filters"
            description="Tickets opened from the support page appear here immediately."
          />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Ticket</TableHead>
                <TableHead>Owner</TableHead>
                <TableHead>Priority</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Updated</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((ticket) => (
                <TableRow
                  key={ticket.id}
                  className="cursor-pointer"
                  onClick={() => {
                    setSelected(ticket);
                    setReply("");
                    setReplyStatus("none");
                  }}
                >
                  <TableCell>
                    <div className="max-w-[320px] truncate text-[12px] text-neutral-200">
                      {ticket.subject}
                    </div>
                    <div className="text-[10px] text-neutral-600">
                      #{ticket.uuid.slice(0, 8)} · {ticket.category} · {ticket.reply_count}{" "}
                      {ticket.reply_count === 1 ? "message" : "messages"}
                    </div>
                  </TableCell>
                  <TableCell>
                    <div className="text-[11.5px] text-neutral-300">{ticket.owner_username}</div>
                    <div className="max-w-[180px] truncate text-[10px] text-neutral-600">
                      {ticket.owner_email}
                    </div>
                  </TableCell>
                  <TableCell>
                    <Badge variant={ticketPriorityTone[ticket.priority] ?? "outline"}>
                      {ticket.priority}
                    </Badge>
                  </TableCell>
                  <TableCell>
                    <Badge variant={ticketStatusTone[ticket.status] ?? "outline"}>
                      {ticket.status}
                    </Badge>
                  </TableCell>
                  <TableCell>
                    <span className="text-[11px] text-neutral-400">
                      {formatRelative(ticket.updated_at)}
                    </span>
                    <div className="text-[10px] text-neutral-700">
                      {formatDateTime(ticket.updated_at)}
                    </div>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}

        {meta ? (
          <Pagination page={meta.page} pages={meta.pages} total={meta.total} onPage={setPage} />
        ) : null}
      </Card>

      <Dialog
        open={selected !== null}
        onOpenChange={(open) => {
          if (!open) {
            setSelected(null);
            setReply("");
            setReplyStatus("none");
          }
        }}
      >
        <DialogContent className="max-h-[90vh] max-w-3xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle className="pr-6">{selected?.subject}</DialogTitle>
            <DialogDescription>
              {selected
                ? `${selected.owner_first || selected.owner_username} <${selected.owner_email}> · opened ${formatDateTime(selected.created_at)}`
                : ""}
            </DialogDescription>
          </DialogHeader>

          {detail.isLoading ? (
            <LoadingTable rows={3} columns={2} />
          ) : detail.isError ? (
            <ErrorNotice message={message(detail.error)} />
          ) : thread ? (
            <div className="space-y-4">
              <div className="flex flex-wrap items-center gap-2">
                <Select
                  value={thread.ticket.status}
                  onValueChange={(value) => update.mutate({ status: value })}
                >
                  <SelectTrigger className="h-8 w-32 text-xs">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {statuses.map((value) => (
                      <SelectItem key={value} value={value}>
                        {value.charAt(0).toUpperCase() + value.slice(1)}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
                <Select
                  value={thread.ticket.priority}
                  onValueChange={(value) => update.mutate({ priority: value })}
                >
                  <SelectTrigger className="h-8 w-32 text-xs">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    {priorities.map((value) => (
                      <SelectItem key={value} value={value}>
                        {value.charAt(0).toUpperCase() + value.slice(1)}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={update.isPending}
                  onClick={() => update.mutate({ assigned_to: "me" })}
                >
                  <UserPlus className="h-3.5 w-3.5" />
                  {thread.ticket.assigned_to ? "Reassign to me" : "Assign to me"}
                </Button>
                {thread.ticket.server_name ? (
                  <Badge variant="muted">{thread.ticket.server_name}</Badge>
                ) : null}
                {thread.ticket.assigned_name ? (
                  <span className="text-[10.5px] text-neutral-600">
                    Assigned to {thread.ticket.assigned_name}
                  </span>
                ) : null}
              </div>

              <div className="max-h-[38vh] space-y-2 overflow-y-auto pr-1">
                {thread.replies.map((entry) => (
                  <div
                    key={entry.id}
                    className={
                      entry.is_staff
                        ? "rounded-md border border-neutral-800 bg-neutral-900/50 px-3 py-2"
                        : "rounded-md border border-neutral-900 bg-neutral-950/40 px-3 py-2"
                    }
                  >
                    <div className="flex items-center justify-between gap-2">
                      <span className="text-[11px] font-medium text-neutral-200">
                        {entry.author_name}
                        {entry.is_staff ? (
                          <span className="ml-1.5 rounded border border-neutral-700 px-1 py-0.5 text-[9px] uppercase tracking-[0.08em] text-neutral-400">
                            Staff
                          </span>
                        ) : null}
                      </span>
                      <span className="text-[10px] text-neutral-600" title={formatDateTime(entry.created_at)}>
                        {formatRelative(entry.created_at)}
                      </span>
                    </div>
                    <p className="mt-1 whitespace-pre-wrap text-[12px] leading-relaxed text-neutral-300">
                      {entry.body}
                    </p>
                  </div>
                ))}
              </div>

              <form
                className="space-y-2"
                onSubmit={(event) => {
                  event.preventDefault();
                  if (!reply.trim()) return;
                  sendReply.mutate();
                }}
              >
                <Textarea
                  value={reply}
                  onChange={(event) => setReply(event.target.value)}
                  rows={3}
                  placeholder="Reply to the customer…"
                  maxLength={5000}
                />
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <Select value={replyStatus} onValueChange={setReplyStatus}>
                      <SelectTrigger className="h-8 w-40 text-xs">
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="none">Leave status</SelectItem>
                        {statuses.map((value) => (
                          <SelectItem key={value} value={value}>
                            Mark {value}
                          </SelectItem>
                        ))}
                      </SelectContent>
                    </Select>
                    {cannedList.length > 0 ? (
                      <Select
                        value={cannedPick}
                        onValueChange={(value) => {
                          setCannedPick("none");
                          if (value === "none") return;
                          const picked = cannedList.find((item) => item.id === value);
                          if (picked) setReply(picked.body);
                        }}
                      >
                        <SelectTrigger className="h-8 w-44 text-xs">
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          <SelectItem value="none">Insert canned reply…</SelectItem>
                          {cannedList.map((item) => (
                            <SelectItem key={item.id} value={item.id}>
                              {item.title}
                            </SelectItem>
                          ))}
                        </SelectContent>
                      </Select>
                    ) : null}
                    <ConfirmDialog
                      title="Delete ticket"
                      description="Permanently delete this ticket and every reply? This cannot be undone."
                      confirmLabel="Delete"
                      pending={remove.isPending}
                      onConfirm={() => remove.mutate()}
                      trigger={
                        <Button variant="destructive-outline" size="sm">
                          <Trash2 className="h-3.5 w-3.5" /> Delete
                        </Button>
                      }
                    />
                  </div>
                  <Button type="submit" size="sm" disabled={sendReply.isPending || !reply.trim()}>
                    <Send className="h-3.5 w-3.5" /> {sendReply.isPending ? "Sending…" : "Send reply"}
                  </Button>
                </div>
              </form>
            </div>
          ) : null}

          <DialogFooter>
            <span className="text-[10px] text-neutral-700">
              Replies notify the ticket owner in the panel.
            </span>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={cannedOpen}
        onOpenChange={(open) => {
          setCannedOpen(open);
          if (!open) setCannedDraft({ title: "", body: "" });
        }}
      >
        <DialogContent className="max-h-[85vh] max-w-2xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle>Canned replies</DialogTitle>
            <DialogDescription>
              Reusable answers for common questions. Insert one into any reply and adjust it before
              sending.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-4">
            <div className="space-y-3 rounded-md border border-neutral-900 p-3">
              <div className="text-[10px] font-medium uppercase tracking-[0.1em] text-neutral-600">
                {cannedDraft.id ? "Edit reply" : "New reply"}
              </div>
              <Input
                value={cannedDraft.title}
                onChange={(event) =>
                  setCannedDraft((current) => ({ ...current, title: event.target.value }))
                }
                placeholder="Title (for example: Restart instructions)"
                maxLength={80}
                aria-label="Canned reply title"
              />
              <Textarea
                value={cannedDraft.body}
                onChange={(event) =>
                  setCannedDraft((current) => ({ ...current, body: event.target.value }))
                }
                placeholder="Reply text…"
                rows={4}
                maxLength={8000}
              />
              <div className="flex justify-end gap-2">
                {cannedDraft.id ? (
                  <Button
                    variant="ghost"
                    size="sm"
                    onClick={() => setCannedDraft({ title: "", body: "" })}
                  >
                    Cancel
                  </Button>
                ) : null}
                <Button
                  size="sm"
                  disabled={
                    saveCanned.isPending || !cannedDraft.title.trim() || !cannedDraft.body.trim()
                  }
                  onClick={() => saveCanned.mutate(cannedDraft)}
                >
                  {cannedDraft.id ? "Save changes" : "Create reply"}
                </Button>
              </div>
            </div>

            {canned.isLoading ? (
              <LoadingTable rows={2} columns={2} />
            ) : canned.isError ? (
              <ErrorNotice message={message(canned.error)} />
            ) : cannedList.length === 0 ? (
              <div className="rounded-md border border-neutral-900 px-3 py-4 text-center text-[11.5px] text-neutral-600">
                No canned replies yet. Create one above.
              </div>
            ) : (
              <div className="divide-y divide-neutral-900 rounded-md border border-neutral-800">
                {cannedList.map((item) => (
                  <div key={item.id} className="flex items-start gap-3 px-3 py-2.5">
                    <div className="min-w-0 flex-1">
                      <div className="text-[12px] font-medium text-neutral-100">{item.title}</div>
                      <p className="mt-0.5 line-clamp-2 whitespace-pre-wrap text-[11px] text-neutral-500">
                        {item.body}
                      </p>
                    </div>
                    <div className="flex shrink-0 items-center gap-1">
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label={`Edit ${item.title}`}
                        onClick={() =>
                          setCannedDraft({ id: item.id, title: item.title, body: item.body })
                        }
                      >
                        <Pencil className="h-3.5 w-3.5" />
                      </Button>
                      <ConfirmDialog
                        title="Delete canned reply"
                        description={`Delete "${item.title}"? Tickets that already used it keep their replies.`}
                        confirmLabel="Delete"
                        destructive
                        pending={removeCanned.isPending}
                        onConfirm={() => removeCanned.mutate(item.id)}
                        trigger={
                          <Button
                            variant="ghost"
                            size="icon-sm"
                            aria-label={`Delete ${item.title}`}
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </Button>
                        }
                      />
                    </div>
                  </div>
                ))}
              </div>
            )}
          </div>
          <DialogFooter>
            <Button variant="secondary" size="sm" onClick={() => setCannedOpen(false)}>
              Close
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
