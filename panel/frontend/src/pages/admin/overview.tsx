import { Link } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import {
  Activity,
  ArrowUpRight,
  Boxes,
  Cpu,
  HardDrive,
  Network,
  Package,
  Server,
  Users,
} from "lucide-react";
import { api } from "@/lib/api";
import {
  cn,
  formatBytes,
  formatDuration,
  formatMegabytes,
  formatRelative,
  percent,
} from "@/lib/utils";
import { buttonVariants } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import {
  ErrorNotice,
  LoadingTable,
  Meter,
  PageHeader,
  Stat,
  StatusBadge,
} from "@/components/common";

function humanizeEvent(event: string): string {
  return event
    .replace(/[:._]/g, " ")
    .replace(/\b\w/g, (letter) => letter.toUpperCase());
}

export default function AdminOverviewPage() {
  const stats = useQuery({
    queryKey: ["admin-stats"],
    queryFn: async () => (await api.admin.stats()).data,
    refetchInterval: 30_000,
  });
  const nodes = useQuery({
    queryKey: ["admin-nodes"],
    queryFn: async () => (await api.admin.nodes()).data,
    refetchInterval: 30_000,
  });

  if (stats.isLoading) {
    return (
      <div>
        <PageHeader eyebrow="Administration" title="Admin overview" />
        <Card>
          <LoadingTable rows={6} columns={5} />
        </Card>
      </div>
    );
  }

  if (stats.error || !stats.data) {
    return (
      <div>
        <PageHeader eyebrow="Administration" title="Admin overview" />
        <ErrorNotice
          message={stats.error instanceof Error ? stats.error.message : "Unable to load panel statistics."}
        />
      </div>
    );
  }

  const data = stats.data;
  const liveNodes = new Map((nodes.data ?? []).map((node) => [node.id, node]));
  const statusEntries = Object.entries(data.status).sort((a, b) => b[1] - a[1]);
  const totalServers = data.counts.servers || 1;
  const totalMemory = data.nodes.reduce((sum, node) => sum + node.memory_mb, 0);
  const totalDisk = data.nodes.reduce((sum, node) => sum + node.disk_mb, 0);
  const usedMemory = data.nodes.reduce((sum, node) => sum + node.used_memory_mb, 0);
  const usedDisk = data.nodes.reduce((sum, node) => sum + node.used_disk_mb, 0);

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Admin overview"
        description="Fleet capacity, resource allocation and recent control-plane activity."
        actions={
          <Link to="/admin/servers?new=1" className={cn(buttonVariants({ size: "sm" }), "gap-1.5")}>
            <Server className="h-3.5 w-3.5" /> New server
          </Link>
        }
      />

      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Stat
          label="Users"
          value={data.counts.users}
          hint="Registered panel accounts"
        />
        <Stat
          label="Servers"
          value={data.counts.servers}
          hint={`${data.counts.allocations_used} of ${data.counts.allocations_total} allocations assigned`}
        />
        <Stat
          label="Nodes"
          value={data.counts.nodes}
          hint={`${data.nodes.filter((node) => node.maintenance).length} in maintenance`}
        />
        <Stat label="Eggs" value={data.counts.eggs} hint="Available templates" />
      </div>

      <div className="mt-4 grid gap-3 md:grid-cols-3">
        <Stat
          label="Allocated memory"
          value={formatMegabytes(data.allocated.memory_mb)}
          hint={`${formatMegabytes(usedMemory)} assigned across ${formatMegabytes(totalMemory)} capacity`}
        />
        <Stat
          label="Allocated disk"
          value={formatMegabytes(data.allocated.disk_mb)}
          hint={`${formatMegabytes(usedDisk)} assigned across ${formatMegabytes(totalDisk)} capacity`}
        />
        <Stat
          label="Backup storage"
          value={formatBytes(data.allocated.backup_bytes)}
          hint="Completed backups on disk"
        />
      </div>

      <div className="mt-6 grid gap-4 xl:grid-cols-[1.5fr_1fr]">
        <Card>
          <CardHeader>
            <CardTitle>Node capacity</CardTitle>
            <CardDescription>
              Committed server limits against each node&apos;s registered capacity.
            </CardDescription>
          </CardHeader>
          <CardContent className="pt-2">
            {data.nodes.length === 0 ? (
              <div className="flex flex-col items-center gap-2 py-10 text-center">
                <Network className="h-6 w-6 text-neutral-700" />
                <p className="text-xs text-neutral-500">No nodes registered yet.</p>
                <Link to="/admin/nodes" className={buttonVariants({ variant: "secondary", size: "sm" })}>
                  Add a node
                </Link>
              </div>
            ) : (
              <div className="space-y-4">
                {data.nodes.map((node) => {
                  const live = liveNodes.get(node.id);
                  return (
                    <div key={node.id} className="rounded border border-neutral-900 bg-neutral-950/40 p-3">
                      <div className="flex flex-wrap items-center justify-between gap-2">
                        <div className="min-w-0">
                          <Link
                            to={`/admin/nodes/${node.id}`}
                            className="truncate text-[12.5px] font-medium text-neutral-100 hover:underline"
                          >
                            {node.name}
                          </Link>
                          <div className="truncate font-mono text-[10.5px] text-neutral-600">{node.fqdn}</div>
                        </div>
                        <div className="flex items-center gap-1.5">
                          <Badge variant="outline">{node.servers} servers</Badge>
                          <StatusBadge
                            status={
                              node.maintenance ? "maintenance" : live?.online ? "online" : "offline"
                            }
                          />
                        </div>
                      </div>
                      <div className="mt-3 grid gap-3 sm:grid-cols-2">
                        <Meter
                          label="Memory"
                          value={node.used_memory_mb}
                          total={Math.max(node.memory_mb, 1)}
                          detail={`${formatMegabytes(node.used_memory_mb)} / ${formatMegabytes(node.memory_mb)}`}
                        />
                        <Meter
                          label="Disk"
                          value={node.used_disk_mb}
                          total={Math.max(node.disk_mb, 1)}
                          detail={`${formatMegabytes(node.used_disk_mb)} / ${formatMegabytes(node.disk_mb)}`}
                        />
                      </div>
                      <div className="mt-2.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[10px] text-neutral-600">
                        <span>{node.cpu_cores} CPU cores</span>
                        <span className="text-neutral-800">/</span>
                        <span>
                          Allocations {node.allocations_used}/{node.allocations_total}
                        </span>
                        <span className="text-neutral-800">/</span>
                        <span>
                          {live?.last_seen_at ? `Seen ${formatRelative(live.last_seen_at)}` : "Daemon never seen"}
                        </span>
                      </div>
                    </div>
                  );
                })}
              </div>
            )}
          </CardContent>
        </Card>

        <div className="space-y-4">
          <Card>
            <CardHeader>
              <CardTitle>Server status</CardTitle>
              <CardDescription>Distribution across the fleet.</CardDescription>
            </CardHeader>
            <CardContent className="space-y-2.5">
              {statusEntries.length === 0 ? (
                <p className="py-4 text-center text-xs text-neutral-600">No servers created yet.</p>
              ) : (
                statusEntries.map(([status, count]) => (
                  <div key={status} className="flex items-center justify-between gap-3">
                    <div className="flex items-center gap-2">
                      <StatusBadge status={status} />
                    </div>
                    <div className="flex flex-1 items-center gap-2">
                      <div className="h-1 flex-1 overflow-hidden rounded-full bg-neutral-900">
                        <div
                          className="h-full rounded-full bg-neutral-400"
                          style={{ width: `${percent(count, totalServers)}%` }}
                        />
                      </div>
                      <span className="tabular w-7 text-right text-[11px] text-neutral-400">{count}</span>
                    </div>
                  </div>
                ))
              )}
            </CardContent>
          </Card>

          <Card>
            <CardHeader>
              <CardTitle>System</CardTitle>
              <CardDescription>Panel runtime information.</CardDescription>
            </CardHeader>
            <CardContent className="space-y-2.5 text-[11.5px]">
              <div className="flex items-center justify-between gap-3">
                <span className="text-neutral-600">Version</span>
                <span className="font-mono text-neutral-300">{data.system.version}</span>
              </div>
              <div className="flex items-center justify-between gap-3">
                <span className="text-neutral-600">Uptime</span>
                <span className="text-neutral-300">{formatDuration(data.system.uptime_seconds)}</span>
              </div>
              <div className="flex items-center justify-between gap-3">
                <span className="text-neutral-600">Cache</span>
                <Badge variant={data.system.redis ? "success" : "warning"}>
                  {data.system.redis ? "Redis" : "In-process"}
                </Badge>
              </div>
              <div className="flex items-center justify-between gap-3">
                <span className="text-neutral-600">Panel URL</span>
                <span className="truncate font-mono text-neutral-400">{data.system.panel_url}</span>
              </div>
            </CardContent>
          </Card>
        </div>
      </div>

      <div className="mt-4 grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
        {[
          { to: "/admin/servers", label: "Servers", icon: Server },
          { to: "/admin/nodes", label: "Nodes", icon: Network },
          { to: "/admin/eggs", label: "Egg library", icon: Package },
          { to: "/admin/users", label: "Users", icon: Users },
        ].map((item) => (
          <Link
            key={item.to}
            to={item.to}
            className="group flex items-center justify-between gap-3 rounded-md border border-neutral-800/80 bg-neutral-950/40 px-4 py-3 transition-colors hover:border-neutral-700"
          >
            <div className="flex items-center gap-2.5">
              <item.icon className="h-4 w-4 text-neutral-600 group-hover:text-neutral-400" />
              <span className="text-[12.5px] text-neutral-300">{item.label}</span>
            </div>
            <ArrowUpRight className="h-3.5 w-3.5 text-neutral-800 group-hover:text-neutral-500" />
          </Link>
        ))}
      </div>

      <Card className="mt-6">
        <CardHeader className="flex-row items-center justify-between">
          <div>
            <CardTitle>Recent activity</CardTitle>
            <CardDescription>Latest server events across the panel.</CardDescription>
          </div>
          <Activity className="h-4 w-4 text-neutral-700" />
        </CardHeader>
        <CardContent className="pt-1">
          {data.recent_activity.length === 0 ? (
            <p className="py-6 text-center text-xs text-neutral-600">No activity recorded yet.</p>
          ) : (
            <div className="divide-y divide-neutral-900">
              {data.recent_activity.map((entry) => (
                <div key={entry.id} className="flex items-center justify-between gap-3 py-2.5">
                  <div className="flex min-w-0 items-center gap-2.5">
                    <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded border border-neutral-800 bg-neutral-900">
                      {entry.event.includes("start") || entry.event.includes("power") ? (
                        <Cpu className="h-3 w-3 text-neutral-500" />
                      ) : entry.event.includes("backup") ? (
                        <HardDrive className="h-3 w-3 text-neutral-500" />
                      ) : entry.event.includes("file") ? (
                        <Boxes className="h-3 w-3 text-neutral-500" />
                      ) : (
                        <Activity className="h-3 w-3 text-neutral-500" />
                      )}
                    </span>
                    <div className="min-w-0">
                      <div className="truncate text-[12px] text-neutral-300">{humanizeEvent(entry.event)}</div>
                      <div className="truncate text-[10px] text-neutral-600">{entry.server}</div>
                    </div>
                  </div>
                  <span className="shrink-0 text-[10px] text-neutral-600">
                    {formatRelative(entry.created_at)}
                  </span>
                </div>
              ))}
            </div>
          )}
        </CardContent>
      </Card>
    </div>
  );
}
