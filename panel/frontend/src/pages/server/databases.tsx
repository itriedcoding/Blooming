import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Database, Eye, EyeOff, KeyRound, Plus, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { ApiError } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/utils";
import {
  databasesApi,
  type AvailableDatabaseHost,
  type ServerDatabase,
} from "@/lib/features/databases";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Badge } from "@/components/ui/badge";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  ConfirmDialog,
  CopyButton,
  EmptyState,
  ErrorNotice,
  LoadingTable,
} from "@/components/common";
import { useServer } from "./layout";

function errorMessage(error: unknown, fallback: string): string {
  return error instanceof ApiError ? error.message : fallback;
}

export default function DatabasesPage() {
  const { server, can } = useServer();
  const uuid = server.uuid;
  const queryClient = useQueryClient();

  const [createOpen, setCreateOpen] = useState(false);
  const [hostId, setHostId] = useState("");
  const [name, setName] = useState("");
  const [remote, setRemote] = useState("%");
  const [revealed, setRevealed] = useState<Record<string, boolean>>({});
  const [issued, setIssued] = useState<{ name: string; password: string } | null>(null);

  const databases = useQuery({
    queryKey: ["server-databases", uuid],
    queryFn: async () => (await databasesApi.list(uuid)).data,
    enabled: Boolean(uuid),
  });

  const hosts = useQuery({
    queryKey: ["server-database-hosts", uuid],
    queryFn: async () => (await databasesApi.hosts(uuid)).data,
    enabled: Boolean(uuid) && can("database.create"),
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["server-databases", uuid] });
    void queryClient.invalidateQueries({ queryKey: ["server-database-hosts", uuid] });
  };

  const create = useMutation({
    mutationFn: () =>
      databasesApi.create(uuid, {
        host_id: hostId,
        name: name.trim() || undefined,
        remote: remote.trim() || "%",
      }),
    onSuccess: (result) => {
      toast.success(`Database ${result.data.name} created`);
      setCreateOpen(false);
      setName("");
      setRemote("%");
      setHostId("");
      if (result.data.password) {
        setIssued({ name: result.data.name, password: result.data.password });
      }
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error, "Unable to create the database")),
  });

  const rotate = useMutation({
    mutationFn: (database: ServerDatabase) => databasesApi.rotatePassword(uuid, database.id),
    onSuccess: (result, database) => {
      setIssued({ name: database.name, password: result.data.password });
      toast.success("Password rotated");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error, "Unable to rotate the password")),
  });

  const remove = useMutation({
    mutationFn: (database: ServerDatabase) => databasesApi.remove(uuid, database.id),
    onSuccess: () => {
      toast.success("Database removed");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error, "Unable to remove the database")),
  });

  const list = databases.data ?? [];
  const availableHosts: AvailableDatabaseHost[] = (hosts.data?.hosts ?? []).filter(
    (host) => host.available,
  );

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-end justify-between gap-2">
        <div>
          <h2 className="text-sm font-medium text-neutral-100">Databases</h2>
          <p className="mt-0.5 text-xs text-neutral-500">
            {list.length} {list.length === 1 ? "database" : "databases"} provisioned on managed hosts
          </p>
        </div>
        {can("database.create") ? (
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <Plus className="h-3.5 w-3.5" /> New database
          </Button>
        ) : null}
      </div>

      {databases.isLoading ? (
        <Card>
          <LoadingTable rows={3} columns={4} />
        </Card>
      ) : databases.isError ? (
        <ErrorNotice message={errorMessage(databases.error, "Unable to load databases")} />
      ) : list.length === 0 ? (
        <EmptyState
          icon={<Database className="h-7 w-7" />}
          title="No databases yet"
          description="Managed databases are provisioned on database hosts configured by an administrator."
          action={
            can("database.create") ? (
              <Button size="sm" onClick={() => setCreateOpen(true)}>
                Create the first database
              </Button>
            ) : undefined
          }
        />
      ) : (
        <div className="divide-y divide-neutral-900 overflow-hidden rounded-md border border-neutral-800">
          {list.map((database) => {
            const open = revealed[database.id] ?? false;
            return (
              <div
                key={database.id}
                className="flex flex-col gap-3 px-4 py-3 sm:flex-row sm:items-center"
              >
                <div className="flex min-w-0 flex-1 items-start gap-3">
                  <span className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded border border-neutral-800 bg-neutral-900">
                    <Database className="h-3.5 w-3.5 text-neutral-500" />
                  </span>
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="truncate font-mono text-[12.5px] font-medium text-neutral-100">
                        {database.name}
                      </span>
                      <Badge variant="outline" className="normal-case tracking-normal">
                        {database.host.name}
                      </Badge>
                    </div>
                    <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-[10.5px] text-neutral-600">
                      <span className="font-mono text-neutral-400">{database.username}</span>
                      <span className="font-mono">
                        {database.host.host}:{database.host.port}
                      </span>
                      <span>remote {database.remote}</span>
                      <span title={formatDateTime(database.created_at)}>
                        created {formatRelative(database.created_at)}
                      </span>
                    </div>
                  </div>
                </div>

                <div className="flex shrink-0 flex-wrap items-center gap-1">
                  {database.password ? (
                    <>
                      <span className="max-w-[190px] truncate rounded border border-neutral-900 bg-neutral-950 px-2 py-1 font-mono text-[10.5px] text-neutral-400">
                        {open ? database.password : "•".repeat(16)}
                      </span>
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label={open ? "Hide password" : "Show password"}
                        onClick={() =>
                          setRevealed((current) => ({ ...current, [database.id]: !open }))
                        }
                      >
                        {open ? <EyeOff className="h-3.5 w-3.5" /> : <Eye className="h-3.5 w-3.5" />}
                      </Button>
                      <CopyButton
                        value={database.password}
                        label="Copy"
                        className="h-7 px-2 text-[11px]"
                      />
                    </>
                  ) : (
                    <span className="text-[10px] text-neutral-600">Credentials hidden</span>
                  )}
                  {can("database.create") ? (
                    <ConfirmDialog
                      title="Rotate database password"
                      description={`Generate a new password for “${database.name}”? Existing applications keep the old password until it is updated.`}
                      confirmLabel="Rotate"
                      destructive={false}
                      pending={rotate.isPending}
                      onConfirm={() => rotate.mutate(database)}
                      trigger={
                        <Button variant="ghost" size="icon-sm" aria-label="Rotate password">
                          <KeyRound className="h-3.5 w-3.5" />
                        </Button>
                      }
                    />
                  ) : null}
                  {can("database.delete") ? (
                    <ConfirmDialog
                      title="Delete database"
                      description={`Delete “${database.name}”? The database record is removed from the panel and cannot be restored.`}
                      confirmLabel="Delete"
                      pending={remove.isPending}
                      onConfirm={() => remove.mutate(database)}
                      trigger={
                        <Button variant="ghost" size="icon-sm" aria-label={`Delete ${database.name}`}>
                          <Trash2 className="h-3.5 w-3.5" />
                        </Button>
                      }
                    />
                  ) : null}
                </div>
              </div>
            );
          })}
        </div>
      )}

      <Dialog open={createOpen} onOpenChange={setCreateOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>New database</DialogTitle>
            <DialogDescription>
              The panel reserves a database name and credentials on the selected host. Apply them to
              your application from the Startup or Files tab.
            </DialogDescription>
          </DialogHeader>

          {hosts.isLoading ? (
            <p className="text-xs text-neutral-500">Loading database hosts…</p>
          ) : availableHosts.length === 0 ? (
            <p className="rounded border border-amber-900/50 bg-amber-950/20 px-3 py-2 text-[11px] text-amber-300">
              No database host with free capacity is available. Ask an administrator to add one or
              lift its maintenance mode.
            </p>
          ) : (
            <div className="space-y-3">
              <div className="space-y-1.5">
                <Label>Database host</Label>
                <Select value={hostId} onValueChange={setHostId}>
                  <SelectTrigger>
                    <SelectValue placeholder="Select a host" />
                  </SelectTrigger>
                  <SelectContent>
                    {availableHosts.map((host) => (
                      <SelectItem key={host.id} value={host.id}>
                        {host.name} · {host.host}:{host.port} ({host.database_count}/
                        {host.max_databases})
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>
              <div className="space-y-1.5">
                <Label htmlFor="database-name">Name (optional)</Label>
                <Input
                  id="database-name"
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  placeholder="Generated automatically"
                  className="font-mono text-xs"
                />
                <p className="text-[10px] text-neutral-600">
                  3-32 letters, numbers or underscores. Leave empty for a generated name.
                </p>
              </div>
              <div className="space-y-1.5">
                <Label htmlFor="database-remote">Remote access</Label>
                <Input
                  id="database-remote"
                  value={remote}
                  onChange={(event) => setRemote(event.target.value)}
                  placeholder="%"
                  className="font-mono text-xs"
                />
                <p className="text-[10px] text-neutral-600">
                  % allows any address. Restrict to a CIDR range or a single address if possible.
                </p>
              </div>
            </div>
          )}

          <DialogFooter>
            <Button variant="secondary" onClick={() => setCreateOpen(false)}>
              Cancel
            </Button>
            <Button
              disabled={!hostId || create.isPending || availableHosts.length === 0}
              onClick={() => create.mutate()}
            >
              Create database
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={issued !== null} onOpenChange={(open) => !open && setIssued(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Database credentials</DialogTitle>
            <DialogDescription>
              This password is shown once. Store it now; it cannot be recovered, only rotated.
            </DialogDescription>
          </DialogHeader>
          {issued ? (
            <div className="space-y-3">
              <div className="rounded border border-neutral-800 bg-neutral-950/60 p-3">
                <div className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">Password</div>
                <div className="mt-1 break-all font-mono text-xs text-neutral-200">
                  {issued.password}
                </div>
              </div>
              <CopyButton value={issued.password} label="Copy password" />
              <p className="text-[10px] text-neutral-600">Database: {issued.name}</p>
            </div>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setIssued(null)}>
              Done
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
