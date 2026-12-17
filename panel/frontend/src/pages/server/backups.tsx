import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Archive, Download, Lock, LockOpen, Plus, RotateCcw, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { formatBytes, formatDateTime, formatRelative } from "@/lib/utils";
import { dataApi, type LockableBackup } from "@/lib/features/data";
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
import { Badge } from "@/components/ui/badge";
import {
  ConfirmDialog,
  EmptyState,
  ErrorNotice,
  LoadingTable,
  Spinner,
  StatusBadge,
} from "@/components/common";
import { useServer } from "./layout";

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "The backup request failed.";
}

const activeStatuses = new Set(["pending", "running", "restoring"]);

export default function BackupsPage() {
  const { server, can } = useServer();
  const uuid = server.uuid;
  const queryClient = useQueryClient();

  const [createOpen, setCreateOpen] = useState(false);
  const [name, setName] = useState("");
  const [ignored, setIgnored] = useState("");

  const backups = useQuery({
    queryKey: ["backups", uuid],
    queryFn: async () => (await api.backups.list(uuid)).data as LockableBackup[],
    enabled: Boolean(uuid),
    refetchInterval: (query) =>
      query.state.data?.some((backup) => activeStatuses.has(backup.status)) ? 4_000 : false,
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["backups", uuid] });
    void queryClient.invalidateQueries({ queryKey: ["server", uuid] });
  };

  const create = useMutation({
    mutationFn: () =>
      api.backups.create(uuid, {
        name: name.trim() || undefined,
        ignored_files: ignored
          .split("\n")
          .map((line) => line.trim())
          .filter(Boolean),
      }),
    onSuccess: () => {
      toast.success("Backup queued");
      setCreateOpen(false);
      setName("");
      setIgnored("");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const remove = useMutation({
    mutationFn: (backup: LockableBackup) => api.backups.remove(uuid, backup.uuid),
    onSuccess: () => {
      toast.success("Backup deleted");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const restore = useMutation({
    mutationFn: (backup: LockableBackup) => api.backups.restore(uuid, backup.uuid),
    onSuccess: () => {
      toast.success("Restore queued");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const toggleLock = useMutation({
    mutationFn: ({ backup, locked }: { backup: LockableBackup; locked: boolean }) =>
      dataApi.setBackupLock(uuid, backup.uuid, locked),
    onSuccess: (result) => {
      toast.success(result.data.locked ? "Backup locked" : "Backup unlocked");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const list = backups.data ?? [];
  const limit = server.feature_limits.backups;
  const pendingCount = list.filter((backup) => activeStatuses.has(backup.status)).length;

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-end justify-between gap-2">
        <div>
          <h2 className="text-sm font-medium text-neutral-100">Backups</h2>
          <p className="mt-0.5 text-xs text-neutral-500">
            {list.length} stored · concurrent limit {limit} · {pendingCount} in progress
          </p>
        </div>
        {can("backup.create") ? (
          <Button size="sm" onClick={() => setCreateOpen(true)} disabled={pendingCount >= limit}>
            <Plus className="h-3.5 w-3.5" /> Create backup
          </Button>
        ) : null}
      </div>

      {pendingCount >= limit ? (
        <p className="rounded border border-amber-900/50 bg-amber-950/20 px-3 py-2 text-[11px] text-amber-300">
          The concurrent backup limit is reached. Wait for the running job to finish before starting
          another.
        </p>
      ) : null}

      {backups.isLoading ? (
        <Card>
          <LoadingTable rows={4} columns={4} />
        </Card>
      ) : backups.isError ? (
        <ErrorNotice message={errorMessage(backups.error)} />
      ) : list.length === 0 ? (
        <EmptyState
          icon={<Archive className="h-7 w-7" />}
          title="No backups yet"
          description="Backups are tar archives of the server volume, stored by the node daemon."
          action={
            can("backup.create") ? (
              <Button size="sm" onClick={() => setCreateOpen(true)}>
                Create the first backup
              </Button>
            ) : undefined
          }
        />
      ) : (
        <div className="divide-y divide-neutral-900 overflow-hidden rounded-md border border-neutral-800">
          {list.map((backup) => {
            const active = activeStatuses.has(backup.status);
            return (
              <div key={backup.id} className="flex flex-col gap-3 px-4 py-3 sm:flex-row sm:items-center">
                <div className="flex min-w-0 flex-1 items-start gap-3">
                  <span className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded border border-neutral-800 bg-neutral-900">
                    {active ? <Spinner /> : <Archive className="h-3.5 w-3.5 text-neutral-500" />}
                  </span>
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="truncate text-[13px] font-medium text-neutral-100">{backup.name}</span>
                      <StatusBadge status={backup.status} />
                      {backup.locked ? (
                        <Badge variant="outline" className="gap-1">
                          <Lock className="h-2.5 w-2.5" /> locked
                        </Badge>
                      ) : null}
                    </div>
                    <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-[10.5px] text-neutral-600">
                      <span className="tabular">{backup.bytes > 0 ? formatBytes(backup.bytes) : "—"}</span>
                      <span>created {formatRelative(backup.created_at)}</span>
                      {backup.completed_at ? (
                        <span title={formatDateTime(backup.completed_at)}>
                          completed {formatRelative(backup.completed_at)}
                        </span>
                      ) : null}
                      {backup.error ? <span className="text-red-400">{backup.error}</span> : null}
                    </div>
                  </div>
                </div>

                <div className="flex shrink-0 items-center gap-1">
                  {can("backup.delete") ? (
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      title={backup.locked ? "Unlock backup" : "Lock backup"}
                      aria-label={backup.locked ? `Unlock ${backup.name}` : `Lock ${backup.name}`}
                      disabled={toggleLock.isPending}
                      onClick={() => toggleLock.mutate({ backup, locked: !backup.locked })}
                    >
                      {backup.locked ? (
                        <LockOpen className="h-3.5 w-3.5" />
                      ) : (
                        <Lock className="h-3.5 w-3.5" />
                      )}
                    </Button>
                  ) : null}
                  {can("backup.download") && backup.status === "completed" ? (
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => window.location.assign(api.backups.downloadUrl(uuid, backup.uuid))}
                    >
                      <Download className="h-3.5 w-3.5" /> Download
                    </Button>
                  ) : null}
                  {can("backup.restore") && backup.status === "completed" ? (
                    <ConfirmDialog
                      title="Restore backup"
                      description={`Restore “${backup.name}”? The current server files are replaced by the archive contents.`}
                      confirmLabel="Restore"
                      destructive={false}
                      pending={restore.isPending}
                      onConfirm={() => restore.mutate(backup)}
                      trigger={
                        <Button variant="ghost" size="sm">
                          <RotateCcw className="h-3.5 w-3.5" /> Restore
                        </Button>
                      }
                    />
                  ) : null}
                  {can("backup.delete") ? (
                    backup.locked ? (
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        disabled
                        title="Unlock this backup before deleting"
                        aria-label={`Delete ${backup.name}`}
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </Button>
                    ) : (
                      <ConfirmDialog
                        title="Delete backup"
                        description={`Delete “${backup.name}”? The archive is removed from the node and cannot be recovered.`}
                        confirmLabel="Delete"
                        pending={remove.isPending}
                        onConfirm={() => remove.mutate(backup)}
                        trigger={
                          <Button variant="ghost" size="icon-sm" aria-label={`Delete ${backup.name}`}>
                            <Trash2 className="h-3.5 w-3.5" />
                          </Button>
                        }
                      />
                    )
                  ) : null}
                </div>
              </div>
            );
          })}
        </div>
      )}

      {!can("backup.create") ? (
        <Badge variant="outline">Your account has read-only backup access on this server</Badge>
      ) : null}

      <Dialog open={createOpen} onOpenChange={setCreateOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Create backup</DialogTitle>
            <DialogDescription>
              The daemon archives the server volume. Excluded paths use server-root-relative paths.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-3">
            <div className="space-y-1.5">
              <Label htmlFor="backup-name">Name</Label>
              <Input
                id="backup-name"
                value={name}
                onChange={(event) => setName(event.target.value)}
                placeholder="Manual backup"
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="ignored-files">Excluded files</Label>
              <Textarea
                id="ignored-files"
                value={ignored}
                onChange={(event) => setIgnored(event.target.value)}
                placeholder={"cache/\nlogs/latest.log"}
                className="font-mono text-xs"
                rows={4}
              />
              <p className="text-[10px] text-neutral-600">One path per line. Leave empty to include everything.</p>
            </div>
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setCreateOpen(false)}>
              Cancel
            </Button>
            <Button disabled={create.isPending} onClick={() => create.mutate()}>
              Create backup
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
