import { useEffect, useState, type ReactNode } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowLeft,
  ArrowRightLeft,
  Plus,
  RefreshCw,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import {
  formatBytes,
  formatDuration,
  formatMegabytes,
  formatRelative,
  percent,
} from "@/lib/utils";
import type { Allocation, InstallDetails } from "@/lib/types";
import { useAuthStore } from "@/stores/auth";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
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
  CopyButton,
  ErrorNotice,
  LoadingTable,
  Meter,
  PageHeader,
  Pagination,
  SearchField,
  Spinner,
  StatusBadge,
} from "@/components/common";

function message(error: unknown, fallback: string): string {
  return error instanceof ApiError ? error.message : fallback;
}

export default function AdminNodeDetailPage() {
  const { id = "" } = useParams();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const rootAdmin = useAuthStore((state) => state.permissions.root_admin);

  const [form, setForm] = useState({
    name: "",
    description: "",
    location: "",
    fqdn: "",
    scheme: "https",
    port: "8443",
    memory: "",
    disk: "",
    cpu: "",
    verifyTls: true,
  });
  const [installResult, setInstallResult] = useState<InstallDetails | null>(null);

  const node = useQuery({
    queryKey: ["admin-node", id],
    queryFn: async () => (await api.admin.node(id)).data,
    enabled: Boolean(id),
  });

  const system = useQuery({
    queryKey: ["node-system", id],
    queryFn: async () => (await api.admin.nodeSystem(id)).data,
    enabled: Boolean(id),
    retry: false,
    refetchOnWindowFocus: false,
  });

  const install = useQuery({
    queryKey: ["node-install", id],
    queryFn: async () => (await api.admin.nodeInstall(id)).data,
    enabled: Boolean(id),
  });

  useEffect(() => {
    if (node.data) {
      setForm({
        name: node.data.name,
        description: node.data.description,
        location: node.data.location,
        fqdn: node.data.fqdn,
        scheme: node.data.scheme,
        port: String(node.data.port),
        memory: String(node.data.memory_mb),
        disk: String(node.data.disk_mb),
        cpu: String(node.data.cpu_cores),
        verifyTls: node.data.verify_tls,
      });
    }
  }, [node.data]);

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["admin-node", id] });
    void queryClient.invalidateQueries({ queryKey: ["admin-nodes"] });
    void queryClient.invalidateQueries({ queryKey: ["admin-stats"] });
  };

  const save = useMutation({
    mutationFn: () =>
      api.admin.updateNode(id, {
        name: form.name.trim(),
        description: form.description.trim(),
        location: form.location.trim(),
        fqdn: form.fqdn.trim(),
        scheme: form.scheme,
        port: Number(form.port),
        memory_mb: Number(form.memory),
        disk_mb: Number(form.disk),
        cpu_cores: Number(form.cpu),
        verify_tls: form.verifyTls,
      }),
    onSuccess: () => {
      toast.success("Node updated");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to update node")),
  });

  const maintenance = useMutation({
    mutationFn: (value: boolean) => api.admin.updateNode(id, { maintenance: value }),
    onSuccess: (_result, value) => {
      toast.success(value ? "Node placed in maintenance" : "Node returned to service");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to change maintenance mode")),
  });

  const rotate = useMutation({
    mutationFn: () => api.admin.rotateToken(id),
    onSuccess: (result) => {
      setInstallResult(result.data);
      toast.success("Node token rotated");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to rotate token")),
  });

  const remove = useMutation({
    mutationFn: () => api.admin.deleteNode(id),
    onSuccess: () => {
      toast.success("Node deleted");
      void queryClient.invalidateQueries({ queryKey: ["admin-nodes"] });
      void queryClient.invalidateQueries({ queryKey: ["admin-stats"] });
      navigate("/admin/nodes");
    },
    onError: (error) => toast.error(message(error, "Unable to delete node")),
  });

  if (node.isLoading) {
    return (
      <Card>
        <LoadingTable rows={6} columns={4} />
      </Card>
    );
  }

  if (node.error || !node.data) {
    return (
      <div className="space-y-4">
        <Link to="/admin/nodes" className="inline-flex items-center gap-1.5 text-[11px] text-neutral-500 hover:text-neutral-50">
          <ArrowLeft className="h-3 w-3" /> Nodes
        </Link>
        <ErrorNotice message={message(node.error, "This node could not be loaded.")} />
      </div>
    );
  }

  const detail = node.data;
  const usage = detail.usage;

  return (
    <div>
      <Link to="/admin/nodes" className="inline-flex items-center gap-1.5 text-[11px] text-neutral-500 hover:text-neutral-50">
        <ArrowLeft className="h-3 w-3" /> Nodes
      </Link>

      <PageHeader
        eyebrow="Node"
        title={detail.name}
        description={`${detail.fqdn}:${detail.port} · ${detail.description || detail.location || "No description"}`}
        actions={
          <>
            <span className="flex items-center gap-2 rounded border border-neutral-800 px-2.5 py-1.5">
              <span className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">Maintenance</span>
              <Switch
                checked={detail.maintenance}
                disabled={maintenance.isPending}
                onCheckedChange={(checked) => maintenance.mutate(checked)}
              />
            </span>
            <Button
              variant="secondary"
              size="sm"
              disabled={!rootAdmin || rotate.isPending}
              onClick={() => rotate.mutate()}
            >
              <RefreshCw className="h-3.5 w-3.5" /> Rotate token
            </Button>
          </>
        }
      />

      <div className="mb-5 flex flex-wrap items-center gap-2">
        <StatusBadge status={detail.status} />
        <Badge variant="outline">{detail.daemon_version ? `daemon v${detail.daemon_version}` : "daemon not seen"}</Badge>
        <Badge variant="outline">{detail.server_count ?? 0} servers</Badge>
        <span className="text-[10.5px] text-neutral-600">
          Last seen {detail.last_seen_at ? formatRelative(detail.last_seen_at) : "never"}
        </span>
      </div>

      <Tabs defaultValue="overview">
        <TabsList className="w-full justify-start">
          <TabsTrigger value="overview">Overview</TabsTrigger>
          <TabsTrigger value="configuration">Configuration</TabsTrigger>
          <TabsTrigger value="allocations">Allocations</TabsTrigger>
          <TabsTrigger value="install">Install</TabsTrigger>
        </TabsList>

        <TabsContent value="overview" className="space-y-4">
          <NodeHistoryCard nodeId={id} memoryTotalMb={detail.memory_mb} />
          <div className="grid gap-4 lg:grid-cols-2">
            <Card>
              <CardHeader>
                <CardTitle>Capacity</CardTitle>
                <CardDescription>Committed server limits against registered capacity.</CardDescription>
              </CardHeader>
              <CardContent className="space-y-3">
                <Meter
                  label="Memory"
                  value={usage?.used_memory_mb ?? 0}
                  total={Math.max(detail.memory_mb, 1)}
                  detail={`${formatMegabytes(usage?.used_memory_mb ?? 0)} / ${formatMegabytes(detail.memory_mb)}`}
                />
                <Meter
                  label="Disk"
                  value={usage?.used_disk_mb ?? 0}
                  total={Math.max(detail.disk_mb, 1)}
                  detail={`${formatMegabytes(usage?.used_disk_mb ?? 0)} / ${formatMegabytes(detail.disk_mb)}`}
                />
                <div className="grid grid-cols-3 gap-2 border-t border-neutral-900 pt-3 text-center">
                  <div>
                    <div className="tabular text-[15px] text-neutral-100">{usage?.servers ?? 0}</div>
                    <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">Servers</div>
                  </div>
                  <div>
                    <div className="tabular text-[15px] text-neutral-100">{detail.cpu_cores}</div>
                    <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">CPU cores</div>
                  </div>
                  <div>
                    <div className="tabular text-[15px] text-neutral-100">
                      {usage?.allocations_used ?? 0}/{usage?.allocations_total ?? 0}
                    </div>
                    <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">Allocations</div>
                  </div>
                </div>
              </CardContent>
            </Card>

            <Card>
              <CardHeader className="flex-row items-center justify-between">
                <div>
                  <CardTitle>Daemon system</CardTitle>
                  <CardDescription>Live information reported by the node.</CardDescription>
                </div>
                <Button
                  variant="ghost"
                  size="icon-sm"
                  aria-label="Refresh system information"
                  disabled={system.isFetching}
                  onClick={() => void system.refetch()}
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${system.isFetching ? "animate-spin" : ""}`} />
                </Button>
              </CardHeader>
              <CardContent>
                {system.isLoading ? (
                  <LoadingTable rows={5} columns={2} />
                ) : system.error ? (
                  <div className="rounded border border-amber-900/60 bg-amber-950/20 px-3 py-3 text-[11.5px] leading-relaxed text-amber-300">
                    <div className="font-medium">Daemon unreachable</div>
                    <div className="mt-1 text-amber-400/80">{message(system.error, "No response from node")}</div>
                    <div className="mt-1.5 text-amber-500/70">
                      Capacity below comes from the panel database and may be stale until the daemon
                      reconnects.
                    </div>
                  </div>
                ) : system.data ? (
                  <div className="grid grid-cols-2 gap-x-4 gap-y-2.5 text-[11.5px]">
                    <Info label="Version" value={system.data.version} />
                    <Info label="Docker" value={system.data.docker_version} />
                    <Info label="Hostname" value={system.data.hostname} />
                    <Info label="OS" value={system.data.os} />
                    <Info label="Kernel" value={system.data.kernel} />
                    <Info label="CPU cores" value={String(system.data.cpu_cores)} />
                    <Info label="Memory" value={formatBytes(system.data.memory_bytes)} />
                    <Info
                      label="Disk free"
                      value={`${formatBytes(system.data.disk_free_bytes)} / ${formatBytes(system.data.disk_bytes)}`}
                    />
                    <Info label="Servers" value={String(system.data.servers)} />
                    <Info label="Uptime" value={formatDuration(system.data.uptime_seconds)} />
                    <div className="col-span-2 flex items-center gap-2 pt-1">
                      <Badge variant={system.data.cgroups_v2 ? "success" : "warning"}>
                        {system.data.cgroups_v2 ? "cgroups v2" : "cgroups v1"}
                      </Badge>
                      <span className="text-[10px] text-neutral-600">
                        {percent(system.data.disk_bytes - system.data.disk_free_bytes, system.data.disk_bytes).toFixed(0)}%
                        disk used
                      </span>
                    </div>
                  </div>
                ) : null}
              </CardContent>
            </Card>
          </div>
        </TabsContent>

        <TabsContent value="configuration" className="space-y-4">
          <Card>
            <CardHeader>
              <CardTitle>Node configuration</CardTitle>
              <CardDescription>
                Changing the address or port does not restart the daemon; update its config.toml and
                restart it to match.
              </CardDescription>
            </CardHeader>
            <CardContent>
              <form
                className="space-y-3"
                onSubmit={(event) => {
                  event.preventDefault();
                  save.mutate();
                }}
              >
                <div className="grid gap-3 sm:grid-cols-2">
                  <Field label="Name">
                    <Input value={form.name} onChange={(event) => setForm({ ...form, name: event.target.value })} />
                  </Field>
                  <Field label="Location">
                    <Input
                      value={form.location}
                      onChange={(event) => setForm({ ...form, location: event.target.value })}
                    />
                  </Field>
                  <Field label="FQDN or IP">
                    <Input value={form.fqdn} onChange={(event) => setForm({ ...form, fqdn: event.target.value })} />
                  </Field>
                  <Field label="Scheme">
                    <Select value={form.scheme} onValueChange={(value) => setForm({ ...form, scheme: value })}>
                      <SelectTrigger>
                        <SelectValue />
                      </SelectTrigger>
                      <SelectContent>
                        <SelectItem value="https">https</SelectItem>
                        <SelectItem value="http">http</SelectItem>
                      </SelectContent>
                    </Select>
                  </Field>
                  <Field label="Daemon port">
                    <Input
                      type="number"
                      value={form.port}
                      onChange={(event) => setForm({ ...form, port: event.target.value })}
                    />
                  </Field>
                  <Field label="CPU cores">
                    <Input
                      type="number"
                      value={form.cpu}
                      onChange={(event) => setForm({ ...form, cpu: event.target.value })}
                    />
                  </Field>
                  <Field label="Memory (MB)">
                    <Input
                      type="number"
                      value={form.memory}
                      onChange={(event) => setForm({ ...form, memory: event.target.value })}
                    />
                  </Field>
                  <Field label="Disk (MB)">
                    <Input
                      type="number"
                      value={form.disk}
                      onChange={(event) => setForm({ ...form, disk: event.target.value })}
                    />
                  </Field>
                  <div className="space-y-1.5 sm:col-span-2">
                    <Label htmlFor="node-description">Description</Label>
                    <Input
                      id="node-description"
                      value={form.description}
                      onChange={(event) => setForm({ ...form, description: event.target.value })}
                    />
                  </div>
                </div>
                <label className="flex items-center gap-2 text-[12px] text-neutral-300">
                  <input
                    type="checkbox"
                    className="h-3.5 w-3.5 accent-white"
                    checked={form.verifyTls}
                    onChange={(event) => setForm({ ...form, verifyTls: event.target.checked })}
                  />
                  Verify the daemon TLS certificate
                </label>
                {save.error ? <ErrorNotice message={message(save.error, "Update failed")} /> : null}
                <div className="flex items-center justify-between gap-3 pt-1">
                  <span className="text-[10px] text-neutral-600">
                    Node ID <span className="font-mono">{detail.id}</span>
                  </span>
                  <Button type="submit" size="sm" disabled={save.isPending}>
                    {save.isPending ? <Spinner className="border-primary-foreground/30 border-t-primary-foreground" /> : null}
                    Save configuration
                  </Button>
                </div>
              </form>
            </CardContent>
          </Card>

          <div className="grid gap-4 lg:grid-cols-2">
            <Card>
              <CardHeader>
                <CardTitle>Daemon authentication</CardTitle>
                <CardDescription>
                  Rotating the token immediately invalidates the current daemon credentials. Update
                  config.toml and restart the daemon afterwards.
                </CardDescription>
              </CardHeader>
              <CardContent className="flex items-center justify-between gap-3">
                <Badge variant="outline">
                  <ShieldCheck className="h-3 w-3" /> token encrypted at rest
                </Badge>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={!rootAdmin || rotate.isPending}
                  onClick={() => rotate.mutate()}
                >
                  Rotate token
                </Button>
              </CardContent>
            </Card>

            <Card className="border-red-900/50">
              <CardHeader>
                <CardTitle>Delete node</CardTitle>
                <CardDescription>
                  A node can only be removed when it hosts no servers. Its daemon must be stopped
                  separately.
                </CardDescription>
              </CardHeader>
              <CardContent>
                <ConfirmDialog
                  title="Delete node"
                  description={`Permanently delete ${detail.name}? This fails while servers are still assigned.`}
                  confirmLabel="Delete node"
                  pending={remove.isPending}
                  onConfirm={() => remove.mutate()}
                  trigger={
                    <Button variant="destructive-outline" size="sm">
                      <Trash2 className="h-3.5 w-3.5" /> Delete node
                    </Button>
                  }
                />
              </CardContent>
            </Card>
          </div>
        </TabsContent>

        <TabsContent value="allocations">
          <AllocationsTab nodeId={id} />
        </TabsContent>

        <TabsContent value="install" className="space-y-4">
          <Card>
            <CardHeader className="flex-row items-center justify-between">
              <div>
                <CardTitle>Installation</CardTitle>
                <CardDescription>
                  Install details for this node. Rotating the token below changes them.
                </CardDescription>
              </div>
              <Badge variant="outline">SFTP {install.data?.sftp_port ?? 2022}</Badge>
            </CardHeader>
            <CardContent>
              {install.isLoading ? (
                <LoadingTable rows={4} columns={2} />
              ) : install.error ? (
                <ErrorNotice message={message(install.error, "Unable to load install details")} />
              ) : install.data ? (
                <InstallDetailsView details={install.data} />
              ) : null}
            </CardContent>
          </Card>
        </TabsContent>
      </Tabs>

      <Dialog open={installResult !== null} onOpenChange={(open) => !open && setInstallResult(null)}>
        <DialogContent className="max-h-[92vh] max-w-2xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle>New node token</DialogTitle>
            <DialogDescription>
              Copy the configuration now and update the daemon. The previous token is already invalid.
            </DialogDescription>
          </DialogHeader>
          {installResult ? <InstallDetailsView details={installResult} /> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setInstallResult(null)}>
              Done
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function Sparkline({
  values,
  max,
  stroke,
}: {
  values: number[];
  max: number;
  stroke: string;
}) {
  if (values.length < 2) {
    return (
      <div className="flex h-16 items-center justify-center px-3 text-center text-[10.5px] leading-relaxed text-neutral-600">
        Not enough samples yet — history gains one point per minute while the node is reachable.
      </div>
    );
  }
  const width = 560;
  const height = 64;
  const step = width / (values.length - 1);
  const ceiling = Math.max(max, 1);
  const points = values
    .map(
      (value, index) =>
        `${(index * step).toFixed(1)},${(height - 4 - (Math.min(value, ceiling) / ceiling) * (height - 8)).toFixed(1)}`,
    )
    .join(" ");
  return (
    <svg viewBox={`0 0 ${width} ${height}`} className="h-16 w-full" preserveAspectRatio="none">
      <polyline points={points} fill="none" stroke={stroke} strokeWidth="1.5" />
    </svg>
  );
}

function NodeHistoryCard({ nodeId, memoryTotalMb }: { nodeId: string; memoryTotalMb: number }) {
  const [hours, setHours] = useState(24);
  const metrics = useQuery({
    queryKey: ["node-metrics", nodeId, hours],
    queryFn: async () => (await api.admin.nodeMetrics(nodeId, hours)).data,
    refetchInterval: 60_000,
  });

  const samples = metrics.data?.samples ?? [];
  const latest = samples[samples.length - 1];
  const cpuPeak = Math.max(100, ...samples.map((sample) => sample.cpu_percent));
  const memoryTotalBytes = Math.max(memoryTotalMb, 1) * 1024 * 1024;

  return (
    <Card>
      <CardHeader className="flex-row items-center justify-between">
        <div>
          <CardTitle>Load history</CardTitle>
          <CardDescription>
            Fleet load on this node, sampled by the panel every minute from the daemon&apos;s live
            stats. Samples are kept for 7 days.
          </CardDescription>
        </div>
        <div className="flex gap-1">
          {[6, 24, 72, 168].map((option) => (
            <Button
              key={option}
              size="sm"
              variant={hours === option ? "secondary" : "ghost"}
              className="h-7 px-2 text-[10.5px]"
              onClick={() => setHours(option)}
            >
              {option >= 24 ? `${option / 24}d` : `${option}h`}
            </Button>
          ))}
        </div>
      </CardHeader>
      <CardContent className="space-y-4">
        {metrics.isLoading ? (
          <LoadingTable rows={2} columns={2} />
        ) : metrics.isError ? (
          <ErrorNotice message={message(metrics.error, "Unable to load node history")} />
        ) : (
          <>
            <div className="grid grid-cols-3 gap-2 text-center">
              <div>
                <div className="tabular text-[15px] text-neutral-100">
                  {latest ? `${latest.servers_running}/${latest.servers_total}` : "—"}
                </div>
                <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">
                  Running / total servers
                </div>
              </div>
              <div>
                <div className="tabular text-[15px] text-neutral-100">
                  {latest ? `${latest.cpu_percent.toFixed(0)}%` : "—"}
                </div>
                <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">
                  Total CPU (all servers)
                </div>
              </div>
              <div>
                <div className="tabular text-[15px] text-neutral-100">
                  {latest ? formatBytes(latest.memory_bytes) : "—"}
                </div>
                <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">
                  Memory in use
                </div>
              </div>
            </div>
            <div>
              <div className="mb-1 text-[10px] uppercase tracking-[0.08em] text-neutral-600">
                CPU load
              </div>
              <div className="rounded border border-neutral-900 bg-neutral-950/50">
                <Sparkline
                  values={samples.map((sample) => sample.cpu_percent)}
                  max={cpuPeak}
                  stroke="#38bdf8"
                />
              </div>
            </div>
            <div>
              <div className="mb-1 text-[10px] uppercase tracking-[0.08em] text-neutral-600">
                Memory used
              </div>
              <div className="rounded border border-neutral-900 bg-neutral-950/50">
                <Sparkline
                  values={samples.map((sample) => sample.memory_bytes)}
                  max={memoryTotalBytes}
                  stroke="#a78bfa"
                />
              </div>
            </div>
          </>
        )}
      </CardContent>
    </Card>
  );
}

function Field({ label, children }: { label: string; children: ReactNode }) {
  return (
    <div className="space-y-1.5">
      <Label>{label}</Label>
      {children}
    </div>
  );
}

function Info({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0">
      <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">{label}</div>
      <div className="truncate text-[11.5px] text-neutral-300">{value}</div>
    </div>
  );
}

function InstallDetailsView({ details }: { details: InstallDetails }) {
  return (
    <div className="space-y-3">
      <div className="grid gap-2 sm:grid-cols-2">
        <Info label="Daemon URL" value={details.daemon_url} />
        <Info label="Config path" value={details.config_path} />
        <Info label="SFTP port" value={String(details.sftp_port)} />
        <Info label="Node ID" value={details.node_id} />
      </div>
      <div className="space-y-1.5">
        <div className="flex items-center justify-between gap-2">
          <Label>Install command</Label>
          <CopyButton value={details.install_command} label="Copy command" />
        </div>
        <pre className="overflow-x-auto rounded border border-neutral-800 bg-neutral-950/60 p-3 font-mono text-[10.5px] leading-relaxed text-neutral-300">
          {details.install_command}
        </pre>
      </div>
      <div className="space-y-1.5">
        <div className="flex items-center justify-between gap-2">
          <Label>config.toml</Label>
          <CopyButton value={details.config_toml} label="Copy config" />
        </div>
        <pre className="max-h-72 overflow-auto rounded border border-neutral-800 bg-neutral-950/60 p-3 font-mono text-[10.5px] leading-relaxed text-neutral-300">
          {details.config_toml}
        </pre>
      </div>
      <p className="rounded border border-amber-900/60 bg-amber-950/20 px-3 py-2 text-[11px] leading-relaxed text-amber-300">
        {details.note}
      </p>
    </div>
  );
}

function AllocationsTab({ nodeId }: { nodeId: string }) {
  const queryClient = useQueryClient();
  const [page, setPage] = useState(1);
  const [search, setSearch] = useState("");
  const [freeOnly, setFreeOnly] = useState(false);
  const [singleOpen, setSingleOpen] = useState(false);
  const [bulkOpen, setBulkOpen] = useState(false);
  const [single, setSingle] = useState({ ip: "0.0.0.0", port: "", alias: "" });
  const [bulk, setBulk] = useState({ ip: "0.0.0.0", start: "25565", end: "25575", alias: "" });

  const allocations = useQuery({
    queryKey: ["node-allocations", nodeId, page, search, freeOnly],
    queryFn: async () =>
      api.admin.allocations(nodeId, {
        page,
        per_page: 25,
        search,
        free: freeOnly || undefined,
      }),
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["node-allocations", nodeId] });
    void queryClient.invalidateQueries({ queryKey: ["admin-node", nodeId] });
    void queryClient.invalidateQueries({ queryKey: ["admin-nodes"] });
  };

  const create = useMutation({
    mutationFn: () =>
      api.admin.createAllocation(nodeId, {
        ip: single.ip.trim(),
        port: Number(single.port),
        alias: single.alias.trim() || undefined,
      }),
    onSuccess: () => {
      toast.success("Allocation added");
      setSingleOpen(false);
      setSingle({ ip: "0.0.0.0", port: "", alias: "" });
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to create allocation")),
  });

  const bulkCreate = useMutation({
    mutationFn: () =>
      api.admin.bulkAllocations(nodeId, {
        ip: bulk.ip.trim(),
        start_port: Number(bulk.start),
        end_port: Number(bulk.end),
        alias: bulk.alias.trim() || undefined,
      }),
    onSuccess: (result) => {
      toast.success(`${result.data.created} created, ${result.data.skipped} skipped`);
      setBulkOpen(false);
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Bulk import failed")),
  });

  const remove = useMutation({
    mutationFn: (allocation: Allocation) => api.admin.deleteAllocation(nodeId, allocation.id),
    onSuccess: () => {
      toast.success("Allocation deleted");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to delete allocation")),
  });

  const list = allocations.data?.data ?? [];
  const meta = allocations.data?.meta;

  return (
    <Card>
      <div className="flex flex-col gap-2 border-b border-neutral-900 p-3 lg:flex-row lg:items-center">
        <SearchField
          value={search}
          onChange={(value) => {
            setSearch(value);
            setPage(1);
          }}
          placeholder="Search IP, port or alias…"
          className="w-full lg:max-w-xs"
        />
        <div className="flex flex-1 items-center gap-1.5">
          <Button
            variant={freeOnly ? "secondary" : "ghost"}
            size="sm"
            onClick={() => {
              setFreeOnly(!freeOnly);
              setPage(1);
            }}
          >
            Free only
          </Button>
          <div className="ml-auto flex items-center gap-1.5">
            <Button variant="secondary" size="sm" onClick={() => setBulkOpen(true)}>
              Bulk range
            </Button>
            <Button size="sm" onClick={() => setSingleOpen(true)}>
              <Plus className="h-3.5 w-3.5" /> Add allocation
            </Button>
          </div>
        </div>
      </div>

      {allocations.isLoading ? (
        <LoadingTable rows={6} columns={4} />
      ) : allocations.error ? (
        <div className="p-3">
          <ErrorNotice message={message(allocations.error, "Unable to load allocations")} />
        </div>
      ) : list.length === 0 ? (
        <p className="px-3 py-10 text-center text-xs text-neutral-600">
          No allocations match. Add a single port or import a range.
        </p>
      ) : (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>Endpoint</TableHead>
              <TableHead>Alias</TableHead>
              <TableHead>Assigned server</TableHead>
              <TableHead>Created</TableHead>
              <TableHead className="text-right">Actions</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {list.map((allocation) => (
              <TableRow key={allocation.id}>
                <TableCell className="font-mono text-[11.5px] text-neutral-200">
                  {allocation.ip}:{allocation.port}
                </TableCell>
                <TableCell className="text-[11.5px] text-neutral-500">{allocation.alias || "—"}</TableCell>
                <TableCell>
                  {allocation.server_id ? (
                    <Link
                      to={`/servers/${allocation.server_uuid}`}
                      className="inline-flex items-center gap-1 text-[11.5px] text-neutral-300 hover:text-neutral-50 hover:underline"
                    >
                      {allocation.server_name ?? "Assigned"} <ArrowRightLeft className="h-3 w-3" />
                    </Link>
                  ) : (
                    <Badge variant="outline">Free</Badge>
                  )}
                </TableCell>
                <TableCell className="text-[10.5px] text-neutral-600">
                  {formatRelative(allocation.created_at)}
                </TableCell>
                <TableCell>
                  <div className="flex justify-end">
                    {allocation.server_id ? (
                      <span className="px-2 text-[10px] text-neutral-700">In use</span>
                    ) : (
                      <ConfirmDialog
                        title="Delete allocation"
                        description={`Remove ${allocation.ip}:${allocation.port} from this node?`}
                        confirmLabel="Delete"
                        pending={remove.isPending}
                        onConfirm={() => remove.mutate(allocation)}
                        trigger={
                          <Button variant="ghost" size="icon-sm" aria-label="Delete allocation">
                            <Trash2 className="h-3.5 w-3.5 text-red-400" />
                          </Button>
                        }
                      />
                    )}
                  </div>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}

      {meta ? <Pagination page={meta.page} pages={meta.pages} total={meta.total} onPage={setPage} /> : null}

      <Dialog open={singleOpen} onOpenChange={setSingleOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Add allocation</DialogTitle>
            <DialogDescription>Reserve one IP and port pair on this node.</DialogDescription>
          </DialogHeader>
          <div className="grid gap-3 sm:grid-cols-2">
            <Field label="IP address">
              <Input value={single.ip} onChange={(event) => setSingle({ ...single, ip: event.target.value })} />
            </Field>
            <Field label="Port">
              <Input
                type="number"
                min={1}
                max={65535}
                value={single.port}
                onChange={(event) => setSingle({ ...single, port: event.target.value })}
              />
            </Field>
            <div className="sm:col-span-2">
              <Field label="Alias (optional)">
                <Input
                  value={single.alias}
                  onChange={(event) => setSingle({ ...single, alias: event.target.value })}
                  placeholder="play.example.com"
                />
              </Field>
            </div>
          </div>
          {create.error ? <ErrorNotice message={message(create.error, "Create failed")} /> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setSingleOpen(false)}>
              Cancel
            </Button>
            <Button disabled={create.isPending || !single.port} onClick={() => create.mutate()}>
              Add allocation
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={bulkOpen} onOpenChange={setBulkOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Import port range</DialogTitle>
            <DialogDescription>
              Creates allocations for every port in the range and skips duplicates. Up to 2000 ports.
            </DialogDescription>
          </DialogHeader>
          <div className="grid gap-3 sm:grid-cols-3">
            <div className="sm:col-span-3">
              <Field label="IP address">
                <Input value={bulk.ip} onChange={(event) => setBulk({ ...bulk, ip: event.target.value })} />
              </Field>
            </div>
            <Field label="Start port">
              <Input
                type="number"
                value={bulk.start}
                onChange={(event) => setBulk({ ...bulk, start: event.target.value })}
              />
            </Field>
            <Field label="End port">
              <Input
                type="number"
                value={bulk.end}
                onChange={(event) => setBulk({ ...bulk, end: event.target.value })}
              />
            </Field>
            <Field label="Alias">
              <Input
                value={bulk.alias}
                onChange={(event) => setBulk({ ...bulk, alias: event.target.value })}
              />
            </Field>
          </div>
          {bulkCreate.error ? <ErrorNotice message={message(bulkCreate.error, "Import failed")} /> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setBulkOpen(false)}>
              Cancel
            </Button>
            <Button disabled={bulkCreate.isPending} onClick={() => bulkCreate.mutate()}>
              Import range
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  );
}
