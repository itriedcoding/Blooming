import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { LifeBuoy, Plus, Send, X } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/utils";
import {
  supportApi,
  ticketPriorityTone,
  ticketStatusTone,
  type Ticket,
  type TicketCategory,
  type TicketPriority,
} from "@/lib/features/support";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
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
  EmptyState,
  ErrorNotice,
  LoadingTable,
  PageHeader,
  Pagination,
} from "@/components/common";

function message(error: unknown): string {
  return error instanceof ApiError ? error.message : "The support request failed.";
}

const statuses = ["all", "open", "pending", "resolved", "closed"] as const;

export default function SupportPage() {
  const queryClient = useQueryClient();
  const [status, setStatus] = useState<string>("all");
  const [page, setPage] = useState(1);
  const [selected, setSelected] = useState<Ticket | null>(null);
  const [reply, setReply] = useState("");
  const [createOpen, setCreateOpen] = useState(false);
  const [subject, setSubject] = useState("");
  const [category, setCategory] = useState<TicketCategory>("general");
  const [priority, setPriority] = useState<TicketPriority>("normal");
  const [serverId, setServerId] = useState("none");
  const [body, setBody] = useState("");

  const tickets = useQuery({
    queryKey: ["support-tickets", status, page],
    queryFn: () =>
      supportApi.tickets({
        page,
        per_page: 20,
        status: status === "all" ? undefined : status,
      }),
  });

  const servers = useQuery({
    queryKey: ["servers"],
    queryFn: async () => (await api.client.servers()).data,
    enabled: createOpen,
  });

  const detail = useQuery({
    queryKey: ["support-ticket", selected?.uuid],
    queryFn: () => supportApi.ticket(selected!.uuid),
    enabled: selected !== null,
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["support-tickets"] });
    if (selected) void queryClient.invalidateQueries({ queryKey: ["support-ticket", selected.uuid] });
  };

  const create = useMutation({
    mutationFn: () =>
      supportApi.createTicket({
        subject: subject.trim(),
        category,
        priority,
        body: body.trim(),
        server_id: serverId === "none" ? undefined : serverId,
      }),
    onSuccess: () => {
      toast.success("Ticket opened");
      setCreateOpen(false);
      setSubject("");
      setBody("");
      setCategory("general");
      setPriority("normal");
      setServerId("none");
      void queryClient.invalidateQueries({ queryKey: ["support-tickets"] });
    },
    onError: (error) => toast.error(message(error)),
  });

  const sendReply = useMutation({
    mutationFn: () => supportApi.reply(selected!.uuid, reply.trim()),
    onSuccess: () => {
      setReply("");
      toast.success("Reply sent");
      invalidate();
    },
    onError: (error) => toast.error(message(error)),
  });

  const close = useMutation({
    mutationFn: () => supportApi.close(selected!.uuid),
    onSuccess: (result) => {
      toast.success("Ticket closed");
      setSelected(result.data);
      invalidate();
    },
    onError: (error) => toast.error(message(error)),
  });

  const list = tickets.data?.data ?? [];
  const meta = tickets.data?.meta;
  const thread = detail.data?.data;

  return (
    <div>
      <PageHeader
        eyebrow="Help"
        title="Support"
        description="Talk to the administrators running this panel. Tickets keep the full reply history and are visible to staff only."
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <Plus className="h-3.5 w-3.5" /> New ticket
          </Button>
        }
      />

      <Card>
        <div className="flex flex-col gap-2 border-b border-neutral-900 p-3 sm:flex-row sm:items-center sm:justify-between">
          <div className="flex flex-wrap items-center gap-1">
            {statuses.map((value) => (
              <button
                key={value}
                type="button"
                onClick={() => {
                  setStatus(value);
                  setPage(1);
                }}
                className={
                  status === value
                    ? "rounded border border-neutral-700 bg-neutral-900 px-2 py-1 text-[11px] text-neutral-100"
                    : "rounded border border-transparent px-2 py-1 text-[11px] text-neutral-500 hover:text-neutral-200"
                }
              >
                {value === "all" ? "All" : value.charAt(0).toUpperCase() + value.slice(1)}
              </button>
            ))}
          </div>
          <span className="text-[10px] text-neutral-600">
            {meta ? `${meta.total} ${meta.total === 1 ? "ticket" : "tickets"}` : "Loading…"}
          </span>
        </div>

        {tickets.isLoading ? (
          <LoadingTable rows={4} columns={4} />
        ) : tickets.isError ? (
          <div className="p-3">
            <ErrorNotice message={message(tickets.error)} />
          </div>
        ) : list.length === 0 ? (
          <EmptyState
            icon={<LifeBuoy className="h-7 w-7" />}
            title={status === "all" ? "No tickets yet" : `No ${status} tickets`}
            description="Open a ticket and an administrator will pick it up. Replies arrive in your notification bell."
            action={
              <Button size="sm" onClick={() => setCreateOpen(true)}>
                Open a ticket
              </Button>
            }
          />
        ) : (
          <div className="divide-y divide-neutral-900">
            {list.map((ticket) => (
              <button
                key={ticket.id}
                type="button"
                onClick={() => {
                  setSelected(ticket);
                  setReply("");
                }}
                className="flex w-full flex-col gap-2 px-4 py-3 text-left transition-colors hover:bg-neutral-900/40 sm:flex-row sm:items-center sm:justify-between"
              >
                <div className="min-w-0">
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="truncate text-[13px] font-medium text-neutral-100">
                      {ticket.subject}
                    </span>
                    <Badge variant={ticketStatusTone[ticket.status] ?? "outline"}>{ticket.status}</Badge>
                    <Badge variant={ticketPriorityTone[ticket.priority] ?? "outline"}>
                      {ticket.priority}
                    </Badge>
                  </div>
                  <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-[10.5px] text-neutral-600">
                    <span className="font-mono text-neutral-700">
                      #{ticket.uuid.slice(0, 8)}
                    </span>
                    <span>{ticket.category}</span>
                    {ticket.server_name ? <span>{ticket.server_name}</span> : null}
                    <span>
                      {ticket.reply_count} {ticket.reply_count === 1 ? "message" : "messages"}
                    </span>
                    <span>updated {formatRelative(ticket.updated_at)}</span>
                  </div>
                </div>
                <span className="shrink-0 text-[10px] text-neutral-700">
                  opened {formatRelative(ticket.created_at)}
                </span>
              </button>
            ))}
          </div>
        )}

        {meta ? (
          <Pagination page={meta.page} pages={meta.pages} total={meta.total} onPage={setPage} />
        ) : null}
      </Card>

      <Dialog open={createOpen} onOpenChange={setCreateOpen}>
        <DialogContent className="max-w-lg">
          <DialogHeader>
            <DialogTitle>New ticket</DialogTitle>
            <DialogDescription>
              Describe the problem with enough detail to reproduce it. Include the server when it is
              relevant.
            </DialogDescription>
          </DialogHeader>
          <form
            className="space-y-3"
            onSubmit={(event) => {
              event.preventDefault();
              create.mutate();
            }}
          >
            <div className="space-y-1.5">
              <Label htmlFor="ticket-subject">Subject</Label>
              <Input
                id="ticket-subject"
                value={subject}
                onChange={(event) => setSubject(event.target.value)}
                placeholder="Short summary of the issue"
                maxLength={140}
                required
                minLength={4}
              />
            </div>
            <div className="grid grid-cols-2 gap-3">
              <div className="space-y-1.5">
                <Label>Category</Label>
                <Select value={category} onValueChange={(value) => setCategory(value as TicketCategory)}>
                  <SelectTrigger className="h-9 text-[13px]">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="general">General</SelectItem>
                    <SelectItem value="technical">Technical</SelectItem>
                    <SelectItem value="billing">Billing</SelectItem>
                    <SelectItem value="abuse">Abuse</SelectItem>
                  </SelectContent>
                </Select>
              </div>
              <div className="space-y-1.5">
                <Label>Priority</Label>
                <Select value={priority} onValueChange={(value) => setPriority(value as TicketPriority)}>
                  <SelectTrigger className="h-9 text-[13px]">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="low">Low</SelectItem>
                    <SelectItem value="normal">Normal</SelectItem>
                    <SelectItem value="high">High</SelectItem>
                    <SelectItem value="urgent">Urgent</SelectItem>
                  </SelectContent>
                </Select>
              </div>
            </div>
            <div className="space-y-1.5">
              <Label>Related server</Label>
              <Select value={serverId} onValueChange={setServerId}>
                <SelectTrigger className="h-9 text-[13px]">
                  <SelectValue placeholder="No server" />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="none">No server</SelectItem>
                  {(servers.data ?? []).map((server) => (
                    <SelectItem key={server.uuid} value={server.uuid}>
                      {server.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="ticket-body">Message</Label>
              <Textarea
                id="ticket-body"
                value={body}
                onChange={(event) => setBody(event.target.value)}
                rows={6}
                minLength={10}
                maxLength={5000}
                placeholder="What happened, what you expected, and what you already tried."
                required
              />
            </div>
            <DialogFooter>
              <Button type="button" variant="secondary" size="sm" onClick={() => setCreateOpen(false)}>
                Cancel
              </Button>
              <Button type="submit" size="sm" disabled={create.isPending}>
                {create.isPending ? "Opening…" : "Open ticket"}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>

      <Dialog
        open={selected !== null}
        onOpenChange={(open) => {
          if (!open) {
            setSelected(null);
            setReply("");
          }
        }}
      >
        <DialogContent className="max-h-[90vh] max-w-2xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle className="pr-6">{selected?.subject}</DialogTitle>
            <DialogDescription>
              #{selected?.uuid.slice(0, 8)} · {selected?.category} · opened{" "}
              {selected ? formatDateTime(selected.created_at) : ""}
            </DialogDescription>
          </DialogHeader>

          {detail.isLoading ? (
            <LoadingTable rows={3} columns={2} />
          ) : detail.isError ? (
            <ErrorNotice message={message(detail.error)} />
          ) : thread ? (
            <div className="space-y-3">
              <div className="flex flex-wrap items-center gap-1.5">
                <Badge variant={ticketStatusTone[thread.ticket.status] ?? "outline"}>
                  {thread.ticket.status}
                </Badge>
                <Badge variant={ticketPriorityTone[thread.ticket.priority] ?? "outline"}>
                  {thread.ticket.priority}
                </Badge>
                {thread.ticket.server_name ? (
                  <Badge variant="muted">{thread.ticket.server_name}</Badge>
                ) : null}
                {thread.ticket.assigned_name ? (
                  <span className="text-[10px] text-neutral-600">
                    Assigned to {thread.ticket.assigned_name}
                  </span>
                ) : null}
              </div>

              <div className="max-h-[42vh] space-y-2 overflow-y-auto pr-1">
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

              {thread.ticket.status === "closed" ? (
                <p className="rounded border border-neutral-800 bg-neutral-950/60 px-3 py-2 text-[11px] text-neutral-500">
                  This ticket is closed. Open a new ticket if the problem returns.
                </p>
              ) : (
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
                    placeholder="Write a reply…"
                    maxLength={5000}
                  />
                  <div className="flex items-center justify-between">
                    <Button
                      type="button"
                      variant="ghost"
                      size="sm"
                      disabled={close.isPending}
                      onClick={() => close.mutate()}
                    >
                      <X className="h-3.5 w-3.5" /> Close ticket
                    </Button>
                    <Button type="submit" size="sm" disabled={sendReply.isPending || !reply.trim()}>
                      <Send className="h-3.5 w-3.5" /> {sendReply.isPending ? "Sending…" : "Send reply"}
                    </Button>
                  </div>
                </form>
              )}
            </div>
          ) : null}
        </DialogContent>
      </Dialog>
    </div>
  );
}
