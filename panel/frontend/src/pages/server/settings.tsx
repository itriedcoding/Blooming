import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Save, ShieldAlert, Tag, X } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/utils";
import type { Activity } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  CopyButton,
  ErrorNotice,
  LoadingTable,
  Pagination,
  Spinner,
} from "@/components/common";
import { useServer } from "./layout";

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "The request failed.";
}

function TagsCard({ uuid, canEdit }: { uuid: string; canEdit: boolean }) {
  const queryClient = useQueryClient();
  const [draft, setDraft] = useState<string[] | null>(null);
  const [input, setInput] = useState("");

  const tagsQuery = useQuery({
    queryKey: ["server-tags", uuid],
    queryFn: async () => (await api.client.tags(uuid)).data.tags,
  });

  const tags = draft ?? tagsQuery.data ?? [];

  const save = useMutation({
    mutationFn: (next: string[]) => api.client.setTags(uuid, next),
    onSuccess: (result) => {
      toast.success("Tags saved");
      setDraft(result.data.tags);
      void queryClient.invalidateQueries({ queryKey: ["server-tags", uuid] });
      void queryClient.invalidateQueries({ queryKey: ["server-extras"] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const addTag = () => {
    const value = input.trim().toLowerCase();
    if (!value) return;
    if (tags.includes(value)) {
      setInput("");
      return;
    }
    if (tags.length >= 10) {
      toast.error("A server can have at most 10 tags");
      return;
    }
    const next = [...tags, value].sort();
    setDraft(next);
    setInput("");
    save.mutate(next);
  };

  const removeTag = (tag: string) => {
    const next = tags.filter((entry) => entry !== tag);
    setDraft(next);
    save.mutate(next);
  };

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <Tag className="h-4 w-4 text-neutral-500" /> Tags
        </CardTitle>
        <CardDescription>
          Labels for organising and filtering servers on the dashboard. Lowercase letters, numbers,
          dashes and underscores, up to 10 per server.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {tagsQuery.isLoading ? (
          <LoadingTable rows={1} columns={2} />
        ) : (
          <>
            <div className="flex flex-wrap gap-1.5">
              {tags.length === 0 ? (
                <span className="text-[11.5px] text-neutral-600">No tags yet.</span>
              ) : (
                tags.map((tag) => (
                  <span
                    key={tag}
                    className="inline-flex items-center gap-1 rounded-full border border-neutral-800 bg-neutral-950 px-2 py-0.5 text-[11px] text-neutral-300"
                  >
                    {tag}
                    {canEdit ? (
                      <button
                        type="button"
                        aria-label={`Remove tag ${tag}`}
                        className="text-neutral-600 transition-colors hover:text-red-400"
                        onClick={() => removeTag(tag)}
                      >
                        <X className="h-3 w-3" />
                      </button>
                    ) : null}
                  </span>
                ))
              )}
            </div>
            {canEdit ? (
              <form
                className="flex max-w-md items-center gap-2"
                onSubmit={(event) => {
                  event.preventDefault();
                  addTag();
                }}
              >
                <Input
                  value={input}
                  onChange={(event) => setInput(event.target.value)}
                  placeholder="Add a tag and press Enter"
                  maxLength={24}
                />
                <Button type="submit" size="sm" variant="secondary" disabled={!input.trim() || save.isPending}>
                  Add
                </Button>
              </form>
            ) : null}
          </>
        )}
      </CardContent>
    </Card>
  );
}

function NotesCard({ uuid, canEdit }: { uuid: string; canEdit: boolean }) {
  const queryClient = useQueryClient();
  const [draft, setDraft] = useState<string | null>(null);
  const [adminDraft, setAdminDraft] = useState<string | null>(null);

  const notesQuery = useQuery({
    queryKey: ["server-notes", uuid],
    queryFn: async () => (await api.client.notes(uuid)).data,
  });

  const notes = draft ?? notesQuery.data?.notes ?? "";
  // admin_notes is only returned to administrators; null means "not an admin".
  const adminNotes = notesQuery.data?.admin_notes ?? null;
  const adminValue = adminDraft ?? adminNotes ?? "";
  const dirty = draft !== null && draft !== (notesQuery.data?.notes ?? "");
  const adminDirty = adminDraft !== null && adminDraft !== (adminNotes ?? "");

  const save = useMutation({
    mutationFn: () => api.client.updateNotes(uuid, notes),
    onSuccess: () => {
      toast.success("Notes saved");
      setDraft(null);
      void queryClient.invalidateQueries({ queryKey: ["server-notes", uuid] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const saveAdmin = useMutation({
    mutationFn: () => api.admin.updateAdminNotes(uuid, adminValue),
    onSuccess: () => {
      toast.success("Administrator note saved");
      setAdminDraft(null);
      void queryClient.invalidateQueries({ queryKey: ["server-notes", uuid] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  return (
    <Card>
      <CardHeader>
        <CardTitle>Notes</CardTitle>
        <CardDescription>
          Private notes about this server, visible to everyone with access to it.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {notesQuery.isLoading ? (
          <LoadingTable rows={2} columns={2} />
        ) : (
          <>
            <Textarea
              value={notes}
              onChange={(event) => setDraft(event.target.value)}
              maxLength={5000}
              rows={4}
              disabled={!canEdit}
              placeholder="Modpack version, world seed, restart conventions…"
              className="max-w-xl"
            />
            {canEdit ? (
              <Button
                size="sm"
                disabled={!dirty || save.isPending}
                onClick={() => save.mutate()}
              >
                {save.isPending ? <Spinner /> : <Save className="h-3.5 w-3.5" />}
                Save notes
              </Button>
            ) : null}
            {adminNotes !== null ? (
              <div className="max-w-xl space-y-2 rounded border border-amber-900/50 bg-amber-950/10 px-3 py-2.5">
                <div className="text-[10px] uppercase tracking-[0.08em] text-amber-500">
                  Administrator note — visible to admins only
                </div>
                <Textarea
                  value={adminValue}
                  onChange={(event) => setAdminDraft(event.target.value)}
                  maxLength={5000}
                  rows={3}
                  placeholder="Internal note about this server…"
                />
                <Button
                  size="sm"
                  variant="secondary"
                  disabled={!adminDirty || saveAdmin.isPending}
                  onClick={() => saveAdmin.mutate()}
                >
                  {saveAdmin.isPending ? <Spinner /> : <Save className="h-3.5 w-3.5" />}
                  Save admin note
                </Button>
              </div>
            ) : null}
          </>
        )}
      </CardContent>
    </Card>
  );
}

export default function ServerSettingsPage() {
  const { server, can } = useServer();
  const uuid = server.uuid;
  const queryClient = useQueryClient();

  const [name, setName] = useState(server.name);
  const [description, setDescription] = useState(server.description);
  const [page, setPage] = useState(1);
  const [activity, setActivity] = useState<Activity | null>(null);

  useEffect(() => {
    setName(server.name);
    setDescription(server.description);
  }, [server.name, server.description]);

  useEffect(() => {
    setPage(1);
  }, [uuid]);

  const activityQuery = useQuery({
    queryKey: ["activity", uuid, page],
    queryFn: async () => api.client.activity(uuid, { page, per_page: 15 }),
    enabled: Boolean(uuid),
  });

  const rename = useMutation({
    mutationFn: () =>
      api.client.rename(uuid, { name: name.trim(), description: description.trim() }),
    onSuccess: () => {
      toast.success("Server details saved");
      void queryClient.invalidateQueries({ queryKey: ["server", uuid] });
      void queryClient.invalidateQueries({ queryKey: ["servers"] });
      void queryClient.invalidateQueries({ queryKey: ["activity", uuid] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const dirty = name.trim() !== server.name || description.trim() !== server.description;

  return (
    <div className="space-y-4">
      <Card>
        <CardHeader>
          <CardTitle>Server details</CardTitle>
          <CardDescription>Rename the server and update its description.</CardDescription>
        </CardHeader>
        <CardContent>
          <form
            className="space-y-3"
            onSubmit={(event) => {
              event.preventDefault();
              if (dirty && name.trim()) rename.mutate();
            }}
          >
            <div className="space-y-1.5">
              <Label htmlFor="server-name">Name</Label>
              <Input
                id="server-name"
                value={name}
                onChange={(event) => setName(event.target.value)}
                maxLength={100}
                disabled={!can("settings.rename")}
                className="max-w-md"
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="server-description">Description</Label>
              <Textarea
                id="server-description"
                value={description}
                onChange={(event) => setDescription(event.target.value)}
                maxLength={1000}
                disabled={!can("settings.rename")}
                className="max-w-xl"
                rows={3}
              />
            </div>
            <div className="flex items-center gap-2">
              {can("settings.rename") ? (
                <Button type="submit" size="sm" disabled={!dirty || !name.trim() || rename.isPending}>
                  {rename.isPending ? <Spinner /> : <Save className="h-3.5 w-3.5" />}
                  Save details
                </Button>
              ) : null}
              {dirty ? (
                <Button
                  type="button"
                  variant="ghost"
                  size="sm"
                  onClick={() => {
                    setName(server.name);
                    setDescription(server.description);
                  }}
                >
                  Reset
                </Button>
              ) : null}
            </div>
          </form>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Identity</CardTitle>
          <CardDescription>Identifiers used by the panel, daemon and API.</CardDescription>
        </CardHeader>
        <CardContent className="space-y-2">
          {[
            { label: "Server UUID", value: server.uuid },
            { label: "Short identifier", value: server.uuid_short },
            { label: "Node", value: `${server.node.name} (${server.node.fqdn})` },
            { label: "Egg", value: `${server.egg.name} (${server.egg.id})` },
          ].map((row) => (
            <div
              key={row.label}
              className="flex flex-wrap items-center justify-between gap-2 rounded border border-neutral-900 px-3 py-2"
            >
              <div className="min-w-0">
                <div className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">{row.label}</div>
                <div className="mt-0.5 truncate font-mono text-[11px] text-neutral-300">{row.value}</div>
              </div>
              <CopyButton value={row.value} label="Copy" />
            </div>
          ))}
          <div className="flex flex-wrap items-center justify-between gap-2 rounded border border-neutral-900 px-3 py-2">
            <div>
              <div className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">Created</div>
              <div className="mt-0.5 text-[11px] text-neutral-300">{formatDateTime(server.created_at)}</div>
            </div>
            <div className="text-right">
              <div className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">Last started</div>
              <div className="mt-0.5 text-[11px] text-neutral-300">
                {server.last_started_at ? formatDateTime(server.last_started_at) : "Never"}
              </div>
            </div>
          </div>
        </CardContent>
      </Card>

      <TagsCard uuid={uuid} canEdit={can("settings.rename")} />
      <NotesCard uuid={uuid} canEdit={can("settings.rename")} />

      <Card>
        <CardHeader>
          <CardTitle>Activity log</CardTitle>
          <CardDescription>Actions recorded for this server, newest first.</CardDescription>
        </CardHeader>
        <CardContent className="p-0">
          {activityQuery.isLoading ? (
            <LoadingTable rows={5} columns={3} />
          ) : activityQuery.isError ? (
            <div className="p-4">
              <ErrorNotice message={errorMessage(activityQuery.error)} />
            </div>
          ) : (activityQuery.data?.data.length ?? 0) === 0 ? (
            <p className="px-4 py-8 text-center text-xs text-neutral-600">No activity recorded yet.</p>
          ) : (
            <Table>
              <TableHeader>
                <TableRow className="hover:bg-transparent">
                  <TableHead>Event</TableHead>
                  <TableHead className="w-36">Actor</TableHead>
                  <TableHead className="w-32">IP</TableHead>
                  <TableHead className="w-32">When</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {activityQuery.data?.data.map((entry) => (
                  <TableRow key={entry.id}>
                    <TableCell>
                      <button
                        type="button"
                        onClick={() => setActivity(entry)}
                        className="text-left text-[12px] text-neutral-200 hover:underline"
                      >
                        {entry.event}
                      </button>
                    </TableCell>
                    <TableCell className="text-[11px] text-neutral-500">
                      {entry.username ?? "system"}
                    </TableCell>
                    <TableCell className="font-mono text-[10.5px] text-neutral-600">{entry.ip || "—"}</TableCell>
                    <TableCell className="text-[10.5px] text-neutral-600" title={formatDateTime(entry.created_at)}>
                      {formatRelative(entry.created_at)}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
          {activityQuery.data && activityQuery.data.data.length > 0 ? (
            <Pagination
              page={activityQuery.data.meta.page}
              pages={activityQuery.data.meta.pages}
              total={activityQuery.data.meta.total}
              onPage={setPage}
            />
          ) : null}
        </CardContent>
      </Card>

      <div className="flex items-start gap-2 rounded border border-neutral-900 bg-neutral-950/40 px-3 py-2.5 text-[10.5px] leading-relaxed text-neutral-600">
        <ShieldAlert className="mt-0.5 h-3.5 w-3.5 shrink-0 text-neutral-600" />
        <span>
          Suspension, deletion and transfers between nodes are administrator-only actions. Contact an
          administrator if this server needs to be moved or removed.
        </span>
      </div>

      <Dialog open={activity !== null} onOpenChange={(open) => !open && setActivity(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{activity?.event}</DialogTitle>
            <DialogDescription>
              {activity ? `${activity.username ?? "system"} · ${activity.ip || "unknown IP"} · ${formatDateTime(activity.created_at)}` : ""}
            </DialogDescription>
          </DialogHeader>
          <pre className="max-h-[320px] overflow-auto rounded border border-neutral-800 bg-neutral-950/60 p-3 font-mono text-[11px] leading-relaxed text-neutral-400">
            {JSON.stringify(activity?.metadata ?? {}, null, 2)}
          </pre>
        </DialogContent>
      </Dialog>
    </div>
  );
}
