import { useState } from "react";
import { Link } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowUpRight, Network, Plus, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { formatMegabytes, formatRelative } from "@/lib/utils";
import type { InstallDetails, Node } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Card, CardContent } from "@/components/ui/card";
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
  ConfirmDialog,
  CopyButton,
  EmptyState,
  ErrorNotice,
  LoadingTable,
  Meter,
  PageHeader,
  Spinner,
  StatusBadge,
} from "@/components/common";

interface NodeForm {
  name: string;
  description: string;
  location: string;
  fqdn: string;
  scheme: string;
  port: string;
  memory: string;
  disk: string;
  cpu: string;
  verifyTls: boolean;
}

const emptyNode: NodeForm = {
  name: "",
  description: "",
  location: "",
  fqdn: "",
  scheme: "https",
  port: "8443",
  memory: "8192",
  disk: "102400",
  cpu: "4",
  verifyTls: true,
};

function message(error: unknown, fallback: string): string {
  return error instanceof ApiError ? error.message : fallback;
}

export default function AdminNodesPage() {
  const queryClient = useQueryClient();
  const [createOpen, setCreateOpen] = useState(false);
  const [form, setForm] = useState<NodeForm>(emptyNode);
  const [created, setCreated] = useState<{ node: Node; install: InstallDetails } | null>(null);

  const nodes = useQuery({
    queryKey: ["admin-nodes"],
    queryFn: async () => (await api.admin.nodes()).data,
    refetchInterval: 30_000,
  });

  const createNode = useMutation({
    mutationFn: () =>
      api.admin.createNode({
        name: form.name.trim(),
        description: form.description.trim(),
        location: form.location.trim(),
        fqdn: form.fqdn.trim(),
        scheme: form.scheme,
        port: Number(form.port),
        verify_tls: form.verifyTls,
        memory_mb: Number(form.memory),
        disk_mb: Number(form.disk),
        cpu_cores: Number(form.cpu),
      }),
    onSuccess: (result) => {
      toast.success("Node created");
      setCreateOpen(false);
      setForm(emptyNode);
      setCreated({ node: result.data, install: result.data.install });
      void queryClient.invalidateQueries({ queryKey: ["admin-nodes"] });
      void queryClient.invalidateQueries({ queryKey: ["admin-stats"] });
    },
    onError: (error) => toast.error(message(error, "Unable to create node")),
  });

  const deleteNode = useMutation({
    mutationFn: (id: string) => api.admin.deleteNode(id),
    onSuccess: () => {
      toast.success("Node deleted");
      void queryClient.invalidateQueries({ queryKey: ["admin-nodes"] });
      void queryClient.invalidateQueries({ queryKey: ["admin-stats"] });
    },
    onError: (error) => toast.error(message(error, "Unable to delete node")),
  });

  const list = nodes.data ?? [];

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Nodes"
        description="Daemon hosts that run containers. Each node authenticates with its own encrypted token."
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <Plus className="h-3.5 w-3.5" /> Add node
          </Button>
        }
      />

      {nodes.isLoading ? (
        <Card>
          <LoadingTable rows={4} columns={4} />
        </Card>
      ) : nodes.error ? (
        <ErrorNotice message={message(nodes.error, "Unable to load nodes")} />
      ) : list.length === 0 ? (
        <EmptyState
          icon={<Network className="h-7 w-7" />}
          title="No nodes registered"
          description="Add a node, then run the generated installation command on that machine to start its daemon."
          action={
            <Button size="sm" onClick={() => setCreateOpen(true)}>
              <Plus className="h-3.5 w-3.5" /> Add your first node
            </Button>
          }
        />
      ) : (
        <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
          {list.map((node) => (
            <Card key={node.id} className="flex flex-col">
              <CardContent className="flex flex-1 flex-col gap-3.5 p-4">
                <div className="flex items-start justify-between gap-2">
                  <div className="min-w-0">
                    <Link
                      to={`/admin/nodes/${node.id}`}
                      className="truncate text-[13px] font-medium text-neutral-100 hover:underline"
                    >
                      {node.name}
                    </Link>
                    <div className="truncate font-mono text-[10.5px] text-neutral-600">{node.fqdn}</div>
                    {node.location ? (
                      <div className="mt-0.5 truncate text-[10px] text-neutral-700">{node.location}</div>
                    ) : null}
                  </div>
                  <div className="flex shrink-0 flex-col items-end gap-1">
                    <StatusBadge status={node.status} />
                    <Badge variant="outline">{node.daemon_version ? `v${node.daemon_version}` : "no daemon"}</Badge>
                  </div>
                </div>

                <div className="space-y-2.5">
                  <Meter
                    label="Memory"
                    value={node.usage?.used_memory_mb ?? 0}
                    total={Math.max(node.memory_mb, 1)}
                    detail={`${formatMegabytes(node.usage?.used_memory_mb ?? 0)} / ${formatMegabytes(node.memory_mb)}`}
                  />
                  <Meter
                    label="Disk"
                    value={node.usage?.used_disk_mb ?? 0}
                    total={Math.max(node.disk_mb, 1)}
                    detail={`${formatMegabytes(node.usage?.used_disk_mb ?? 0)} / ${formatMegabytes(node.disk_mb)}`}
                  />
                </div>

                <div className="grid grid-cols-3 gap-2 border-t border-neutral-900 pt-3 text-center">
                  <div>
                    <div className="tabular text-[13px] text-neutral-200">{node.usage?.servers ?? 0}</div>
                    <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">Servers</div>
                  </div>
                  <div>
                    <div className="tabular text-[13px] text-neutral-200">{node.cpu_cores}</div>
                    <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">Cores</div>
                  </div>
                  <div>
                    <div className="tabular text-[13px] text-neutral-200">
                      {node.usage?.allocations_used ?? 0}/{node.usage?.allocations_total ?? 0}
                    </div>
                    <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">Allocations</div>
                  </div>
                </div>

                <div className="flex items-center justify-between gap-2">
                  <span className="text-[10px] text-neutral-600">
                    {node.last_seen_at ? `Seen ${formatRelative(node.last_seen_at)}` : "Never connected"}
                  </span>
                  <div className="flex items-center gap-1">
                    <Link to={`/admin/nodes/${node.id}`} className="text-[11px] text-neutral-400 hover:text-neutral-50">
                      Manage <ArrowUpRight className="inline h-3 w-3" />
                    </Link>
                    <ConfirmDialog
                      title="Delete node"
                      description={`Delete ${node.name}? This is only allowed when the node hosts no servers.`}
                      confirmLabel="Delete node"
                      pending={deleteNode.isPending}
                      onConfirm={() => deleteNode.mutate(node.id)}
                      trigger={
                        <Button variant="ghost" size="icon-sm" aria-label="Delete node">
                          <Trash2 className="h-3.5 w-3.5 text-red-400" />
                        </Button>
                      }
                    />
                  </div>
                </div>
              </CardContent>
            </Card>
          ))}
        </div>
      )}

      <Dialog
        open={createOpen}
        onOpenChange={(open) => {
          setCreateOpen(open);
          if (!open) setForm(emptyNode);
        }}
      >
        <DialogContent className="max-h-[92vh] max-w-xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle>Add node</DialogTitle>
            <DialogDescription>
              Capacity is committed against server limits. The daemon listens on the configured port
              and authenticates with a generated token.
            </DialogDescription>
          </DialogHeader>
          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5 sm:col-span-2">
              <Label htmlFor="node-name">Name</Label>
              <Input
                id="node-name"
                value={form.name}
                onChange={(event) => setForm({ ...form, name: event.target.value })}
                placeholder="node-eu-1"
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="node-fqdn">FQDN or IP</Label>
              <Input
                id="node-fqdn"
                value={form.fqdn}
                onChange={(event) => setForm({ ...form, fqdn: event.target.value })}
                placeholder="node1.example.com"
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="node-location">Location</Label>
              <Input
                id="node-location"
                value={form.location}
                onChange={(event) => setForm({ ...form, location: event.target.value })}
                placeholder="Frankfurt"
              />
            </div>
            <div className="space-y-1.5">
              <Label>Scheme</Label>
              <Select value={form.scheme} onValueChange={(value) => setForm({ ...form, scheme: value })}>
                <SelectTrigger>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="https">https</SelectItem>
                  <SelectItem value="http">http</SelectItem>
                </SelectContent>
              </Select>
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="node-port">Daemon port</Label>
              <Input
                id="node-port"
                type="number"
                value={form.port}
                onChange={(event) => setForm({ ...form, port: event.target.value })}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="node-memory">Memory (MB)</Label>
              <Input
                id="node-memory"
                type="number"
                min={512}
                value={form.memory}
                onChange={(event) => setForm({ ...form, memory: event.target.value })}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="node-disk">Disk (MB)</Label>
              <Input
                id="node-disk"
                type="number"
                min={1024}
                value={form.disk}
                onChange={(event) => setForm({ ...form, disk: event.target.value })}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="node-cpu">CPU cores</Label>
              <Input
                id="node-cpu"
                type="number"
                min={1}
                value={form.cpu}
                onChange={(event) => setForm({ ...form, cpu: event.target.value })}
              />
            </div>
            <div className="space-y-1.5 sm:col-span-2">
              <Label htmlFor="node-desc">Description</Label>
              <Textarea
                id="node-desc"
                value={form.description}
                onChange={(event) => setForm({ ...form, description: event.target.value })}
                placeholder="Hardware or network notes"
                className="min-h-[60px]"
              />
            </div>
            <label className="flex items-center gap-2 text-[12px] text-neutral-300 sm:col-span-2">
              <input
                type="checkbox"
                className="h-3.5 w-3.5 accent-white"
                checked={form.verifyTls}
                onChange={(event) => setForm({ ...form, verifyTls: event.target.checked })}
              />
              Verify the daemon TLS certificate
            </label>
          </div>

          {createNode.error ? (
            <ErrorNotice message={message(createNode.error, "Unable to create node")} />
          ) : null}

          <DialogFooter>
            <Button variant="secondary" onClick={() => setCreateOpen(false)}>
              Cancel
            </Button>
            <Button
              disabled={createNode.isPending || !form.name.trim() || !form.fqdn.trim()}
              onClick={() => createNode.mutate()}
            >
              {createNode.isPending ? <Spinner className="border-primary-foreground/30 border-t-primary-foreground" /> : null}
              Create node
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={created !== null} onOpenChange={(open) => !open && setCreated(null)}>
        <DialogContent className="max-h-[92vh] max-w-2xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle>Install {created?.node.name}</DialogTitle>
            <DialogDescription>
              Run this on the node host as root. The token is embedded in the configuration and is
              only shown here.
            </DialogDescription>
          </DialogHeader>
          {created ? (
            <div className="space-y-3">
              <div className="grid gap-2 sm:grid-cols-2">
                <ReadOnly label="Daemon URL" value={created.install.daemon_url} />
                <ReadOnly label="Config path" value={created.install.config_path} />
                <ReadOnly label="SFTP port" value={String(created.install.sftp_port)} />
                <ReadOnly label="Node ID" value={created.install.node_id} />
              </div>
              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <Label>Install command</Label>
                  <CopyButton value={created.install.install_command} label="Copy command" />
                </div>
                <pre className="overflow-x-auto rounded border border-neutral-800 bg-neutral-950/60 p-3 font-mono text-[10.5px] leading-relaxed text-neutral-300">
                  {created.install.install_command}
                </pre>
              </div>
              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <Label>config.toml</Label>
                  <CopyButton value={created.install.config_toml} label="Copy config" />
                </div>
                <pre className="max-h-64 overflow-auto rounded border border-neutral-800 bg-neutral-950/60 p-3 font-mono text-[10.5px] leading-relaxed text-neutral-300">
                  {created.install.config_toml}
                </pre>
              </div>
              <p className="rounded border border-amber-900/60 bg-amber-950/20 px-3 py-2 text-[11px] leading-relaxed text-amber-300">
                {created.install.note}
              </p>
            </div>
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setCreated(null)}>
              Done
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function ReadOnly({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0 rounded border border-neutral-900 px-2.5 py-2">
      <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">{label}</div>
      <div className="truncate font-mono text-[11px] text-neutral-300">{value}</div>
    </div>
  );
}
