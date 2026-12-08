import { useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Database,
  ListTree,
  Pencil,
  Plus,
  Server,
  Trash2,
  Wifi,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { formatRelative } from "@/lib/utils";
import {
  adminDatabasesApi,
  type DatabaseHost,
  type HostConnectionTest,
} from "@/lib/features/databases";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Badge } from "@/components/ui/badge";
import { Switch } from "@/components/ui/switch";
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
} from "@/components/common";

function errorMessage(error: unknown, fallback: string): string {
  return error instanceof ApiError ? error.message : fallback;
}

interface HostFormState {
  name: string;
  host: string;
  port: string;
  username: string;
  password: string;
  maxDatabases: string;
  nodeId: string;
  maintenance: boolean;
}

const emptyForm: HostFormState = {
  name: "",
  host: "",
  port: "3306",
  username: "",
  password: "",
  maxDatabases: "100",
  nodeId: "",
  maintenance: false,
};

export default function DatabaseHostsPage() {
  const queryClient = useQueryClient();
  const [formOpen, setFormOpen] = useState(false);
  const [editing, setEditing] = useState<DatabaseHost | null>(null);
  const [form, setForm] = useState<HostFormState>(emptyForm);
  const [tests, setTests] = useState<Record<string, HostConnectionTest>>({});
  const [viewing, setViewing] = useState<DatabaseHost | null>(null);

  const hosts = useQuery({
    queryKey: ["admin-database-hosts"],
    queryFn: async () => (await adminDatabasesApi.hosts()).data,
  });

  const nodes = useQuery({
    queryKey: ["admin-nodes"],
    queryFn: async () => (await api.admin.nodes()).data,
  });

  const hostDatabases = useQuery({
    queryKey: ["admin-database-host-databases", viewing?.id],
    queryFn: async () => (await adminDatabasesApi.hostDatabases(viewing!.id)).data,
    enabled: viewing !== null,
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["admin-database-hosts"] });
    void queryClient.invalidateQueries({ queryKey: ["admin-database-host-databases"] });
  };

  const save = useMutation({
    mutationFn: async () => {
      const payload = {
        name: form.name,
        host: form.host,
        port: Number(form.port),
        username: form.username,
        password: form.password || undefined,
        max_databases: Number(form.maxDatabases),
        node_id: form.nodeId,
        maintenance: form.maintenance,
      };
      if (editing) {
        return adminDatabasesApi.updateHost(editing.id, payload);
      }
      return adminDatabasesApi.createHost(payload);
    },
    onSuccess: () => {
      toast.success(editing ? "Database host updated" : "Database host created");
      setFormOpen(false);
      setEditing(null);
      setForm(emptyForm);
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error, "Unable to save the host")),
  });

  const remove = useMutation({
    mutationFn: (host: DatabaseHost) => adminDatabasesApi.deleteHost(host.id),
    onSuccess: () => {
      toast.success("Database host deleted");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error, "Unable to delete the host")),
  });

  const test = useMutation({
    mutationFn: (host: DatabaseHost) => adminDatabasesApi.testHost(host.id),
    onSuccess: (result, host) => {
      setTests((current) => ({ ...current, [host.id]: result.data }));
      if (result.data.reachable) {
        toast.success(`Reached ${result.data.address} in ${result.data.latency_ms} ms`);
      } else {
        toast.error(result.data.error || "The host did not accept a connection");
      }
    },
    onError: (error) => toast.error(errorMessage(error, "Unable to test the host")),
  });

  const openCreate = () => {
    setEditing(null);
    setForm(emptyForm);
    setFormOpen(true);
  };

  const openEdit = (host: DatabaseHost) => {
    setEditing(host);
    setForm({
      name: host.name,
      host: host.host,
      port: String(host.port),
      username: host.username,
      password: "",
      maxDatabases: String(host.max_databases),
      nodeId: host.node_id ?? "",
      maintenance: host.maintenance,
    });
    setFormOpen(true);
  };

  const list = hosts.data ?? [];
  const nodeOptions = nodes.data ?? [];
  const totalDatabases = useMemo(
    () => list.reduce((sum, host) => sum + host.database_count, 0),
    [list],
  );

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Database hosts"
        description="Managed MySQL and MariaDB hosts that server owners can provision databases on."
        actions={
          <>
            <span className="hidden h-8 items-center gap-1.5 rounded border border-neutral-800 px-3 text-[11px] text-neutral-300 sm:inline-flex">
              <span className="tabular">{totalDatabases}</span>
              <span className="text-neutral-600">databases</span>
            </span>
            <Button size="sm" onClick={openCreate}>
              <Plus className="h-3.5 w-3.5" /> New host
            </Button>
          </>
        }
      />

      <Card>
        {hosts.isLoading ? (
          <LoadingTable rows={4} columns={5} />
        ) : hosts.error ? (
          <div className="p-3">
            <ErrorNotice message={errorMessage(hosts.error, "Unable to load database hosts")} />
          </div>
        ) : list.length === 0 ? (
          <EmptyState
            icon={<Database className="h-7 w-7" />}
            title="No database hosts"
            description="Add a MySQL or MariaDB host so server owners can create databases from their server."
            action={
              <Button size="sm" onClick={openCreate}>
                Add the first host
              </Button>
            }
          />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Host</TableHead>
                <TableHead>Node</TableHead>
                <TableHead>Databases</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Last test</TableHead>
                <TableHead className="text-right">Actions</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((host) => {
                const result = tests[host.id];
                const usage = host.max_databases > 0
                  ? Math.min(100, (host.database_count / host.max_databases) * 100)
                  : 100;
                return (
                  <TableRow key={host.id}>
                    <TableCell>
                      <div className="flex items-center gap-2.5">
                        <span className="flex h-7 w-7 items-center justify-center rounded border border-neutral-800 bg-neutral-900">
                          <Database className="h-3.5 w-3.5 text-neutral-500" />
                        </span>
                        <div className="min-w-0">
                          <div className="truncate text-[12.5px] font-medium text-neutral-100">
                            {host.name}
                          </div>
                          <div className="truncate font-mono text-[10px] text-neutral-600">
                            {host.host}:{host.port}
                            {host.has_password ? " · credentials stored" : " · no password"}
                          </div>
                        </div>
                      </div>
                    </TableCell>
                    <TableCell>
                      <span className="inline-flex items-center gap-1 text-[11px] text-neutral-400">
                        <Server className="h-3 w-3 text-neutral-600" />
                        {host.node_name || "Any node"}
                      </span>
                    </TableCell>
                    <TableCell>
                      <div className="w-32 space-y-1">
                        <div className="tabular text-[11px] text-neutral-300">
                          {host.database_count} / {host.max_databases}
                        </div>
                        <div className="h-1 overflow-hidden rounded-full bg-neutral-900">
                          <div
                            className={
                              usage > 90
                                ? "h-full rounded-full bg-red-500"
                                : usage > 70
                                  ? "h-full rounded-full bg-amber-400"
                                  : "h-full rounded-full bg-neutral-300"
                            }
                            style={{ width: `${usage}%` }}
                          />
                        </div>
                      </div>
                    </TableCell>
                    <TableCell>
                      {host.maintenance ? (
                        <Badge variant="warning">Maintenance</Badge>
                      ) : (
                        <Badge variant="success">Available</Badge>
                      )}
                    </TableCell>
                    <TableCell>
                      {result ? (
                        <div className="text-[10.5px]">
                          <span
                            className={
                              result.reachable ? "text-emerald-400" : "text-red-400"
                            }
                          >
                            {result.reachable ? "Reachable" : "Unreachable"}
                          </span>
                          <div className="text-neutral-600">
                            {result.reachable
                              ? `${result.latency_ms} ms`
                              : result.error.slice(0, 48) || "connection failed"}
                          </div>
                        </div>
                      ) : (
                        <span className="text-[10.5px] text-neutral-600">Not tested</span>
                      )}
                    </TableCell>
                    <TableCell>
                      <div className="flex items-center justify-end gap-1">
                        <Button
                          variant="ghost"
                          size="sm"
                          disabled={test.isPending}
                          onClick={() => test.mutate(host)}
                        >
                          <Wifi className="h-3.5 w-3.5" /> Test
                        </Button>
                        <Button variant="ghost" size="sm" onClick={() => setViewing(host)}>
                          <ListTree className="h-3.5 w-3.5" /> Databases
                        </Button>
                        <Button
                          variant="ghost"
                          size="icon-sm"
                          aria-label={`Edit ${host.name}`}
                          onClick={() => openEdit(host)}
                        >
                          <Pencil className="h-3.5 w-3.5" />
                        </Button>
                        <ConfirmDialog
                          title="Delete database host"
                          description={`Delete “${host.name}”? Hosts with provisioned databases cannot be removed.`}
                          confirmLabel="Delete"
                          pending={remove.isPending}
                          onConfirm={() => remove.mutate(host)}
                          trigger={
                            <Button
                              variant="ghost"
                              size="icon-sm"
                              aria-label={`Delete ${host.name}`}
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </Button>
                          }
                        />
                      </div>
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        )}
      </Card>

      <Dialog
        open={formOpen}
        onOpenChange={(open) => {
          setFormOpen(open);
          if (!open) setEditing(null);
        }}
      >
        <DialogContent className="max-h-[90vh] overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{editing ? "Edit database host" : "New database host"}</DialogTitle>
            <DialogDescription>
              Connection details for the MySQL or MariaDB server. The password is encrypted with the
              panel key and never shown again.
            </DialogDescription>
          </DialogHeader>

          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5 sm:col-span-2">
              <Label htmlFor="host-name">Display name</Label>
              <Input
                id="host-name"
                value={form.name}
                onChange={(event) => setForm({ ...form, name: event.target.value })}
                placeholder="Primary databases"
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="host-address">Hostname</Label>
              <Input
                id="host-address"
                value={form.host}
                onChange={(event) => setForm({ ...form, host: event.target.value })}
                placeholder="db.example.com"
                className="font-mono text-xs"
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="host-port">Port</Label>
              <Input
                id="host-port"
                type="number"
                value={form.port}
                onChange={(event) => setForm({ ...form, port: event.target.value })}
                className="font-mono text-xs"
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="host-user">Admin username</Label>
              <Input
                id="host-user"
                value={form.username}
                onChange={(event) => setForm({ ...form, username: event.target.value })}
                placeholder="blooming"
                className="font-mono text-xs"
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="host-password">Admin password</Label>
              <Input
                id="host-password"
                type="password"
                value={form.password}
                onChange={(event) => setForm({ ...form, password: event.target.value })}
                placeholder={editing?.has_password ? "Leave empty to keep current" : "Optional"}
                className="font-mono text-xs"
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="host-max">Database limit</Label>
              <Input
                id="host-max"
                type="number"
                value={form.maxDatabases}
                onChange={(event) => setForm({ ...form, maxDatabases: event.target.value })}
                className="font-mono text-xs"
              />
            </div>
            <div className="space-y-1.5">
              <Label>Node</Label>
              <Select
                value={form.nodeId || "none"}
                onValueChange={(value) =>
                  setForm({ ...form, nodeId: value === "none" ? "" : value })
                }
              >
                <SelectTrigger>
                  <SelectValue placeholder="Any node" />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="none">Any node</SelectItem>
                  {nodeOptions.map((node) => (
                    <SelectItem key={node.id} value={node.id}>
                      {node.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
            <div className="flex items-center justify-between rounded border border-neutral-900 px-3 py-2 sm:col-span-2">
              <div>
                <div className="text-[12px] text-neutral-200">Maintenance mode</div>
                <div className="text-[10px] text-neutral-600">
                  Blocks new databases while keeping existing ones online.
                </div>
              </div>
              <Switch
                checked={form.maintenance}
                onCheckedChange={(checked) => setForm({ ...form, maintenance: checked })}
              />
            </div>
          </div>

          <DialogFooter>
            <Button variant="secondary" onClick={() => setFormOpen(false)}>
              Cancel
            </Button>
            <Button
              disabled={save.isPending || !form.name.trim() || !form.host.trim()}
              onClick={() => save.mutate()}
            >
              {editing ? "Save changes" : "Create host"}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={viewing !== null} onOpenChange={(open) => !open && setViewing(null)}>
        <DialogContent className="max-w-3xl">
          <DialogHeader>
            <DialogTitle>{viewing?.name} databases</DialogTitle>
            <DialogDescription>
              Every database provisioned on {viewing?.host}:{viewing?.port}, with its owning server.
            </DialogDescription>
          </DialogHeader>
          {hostDatabases.isLoading ? (
            <LoadingTable rows={3} columns={4} />
          ) : hostDatabases.error ? (
            <ErrorNotice message={errorMessage(hostDatabases.error, "Unable to load databases")} />
          ) : (hostDatabases.data ?? []).length === 0 ? (
            <p className="py-6 text-center text-xs text-neutral-500">
              No databases are provisioned on this host yet.
            </p>
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>Database</TableHead>
                  <TableHead>Server</TableHead>
                  <TableHead>Owner</TableHead>
                  <TableHead>Remote</TableHead>
                  <TableHead>Created</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {(hostDatabases.data ?? []).map((database) => (
                  <TableRow key={database.id}>
                    <TableCell>
                      <div className="font-mono text-[11.5px] text-neutral-200">{database.name}</div>
                      <div className="font-mono text-[10px] text-neutral-600">{database.username}</div>
                    </TableCell>
                    <TableCell>
                      <div className="text-[11.5px] text-neutral-300">{database.server.name}</div>
                      <div className="font-mono text-[9.5px] text-neutral-700">
                        {database.server.uuid.slice(0, 8)}
                      </div>
                    </TableCell>
                    <TableCell className="text-[11.5px] text-neutral-400">
                      {database.owner}
                    </TableCell>
                    <TableCell className="font-mono text-[10.5px] text-neutral-500">
                      {database.remote}
                    </TableCell>
                    <TableCell className="text-[10.5px] text-neutral-500">
                      {formatRelative(database.created_at)}
                    </TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </DialogContent>
      </Dialog>
    </div>
  );
}
