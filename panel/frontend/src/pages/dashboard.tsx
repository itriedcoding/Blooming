import { Link } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import { ArrowUpRight, Plus, Server as ServerIcon } from "lucide-react";
import { api } from "@/lib/api";
import { cn, formatBytes, formatMegabytes, serverAddress } from "@/lib/utils";
import { useAuthStore } from "@/stores/auth";
import { buttonVariants } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Meter, EmptyState, PageHeader, Stat, StatusBadge, LoadingTable } from "@/components/common";

export default function DashboardPage() {
  const user = useAuthStore((state) => state.user);
  const permissions = useAuthStore((state) => state.permissions);

  const servers = useQuery({
    queryKey: ["servers"],
    queryFn: async () => (await api.client.servers()).data,
  });

  const utilization = useQuery({
    queryKey: ["utilization"],
    queryFn: async () => (await api.client.utilization()).data,
    refetchInterval: 8_000,
    enabled: (servers.data?.length ?? 0) > 0,
  });

  const list = servers.data ?? [];
  const running = list.filter((server) => server.status === "running").length;
  const memory = list.reduce((sum, server) => sum + server.limits.memory_mb, 0);
  const disk = list.reduce((sum, server) => sum + server.limits.disk_mb, 0);
  const firstName = user?.name_first || user?.username || "there";

  return (
    <div>
      <PageHeader
        eyebrow="Control plane"
        title={`Welcome back, ${firstName}`}
        description="Every server you can access, with live resource usage from the node daemons."
        actions={
          <>
            <span className="hidden h-8 items-center gap-1.5 rounded border border-neutral-800 px-3 text-[11px] text-neutral-300 sm:inline-flex">
              <span className="tabular">{list.length}</span>
              <span className="text-neutral-600">servers</span>
            </span>
            {permissions.admin ? (
              <Link
                to="/admin/servers?new=1"
                className={cn(buttonVariants({ size: "sm" }), "gap-1.5")}
              >
                <Plus className="h-3.5 w-3.5" /> New server
              </Link>
            ) : null}
          </>
        }
      />

      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Stat label="Servers" value={list.length} hint={`${list.length - running} not running`} />
        <Stat label="Running" value={running} hint={running === list.length && list.length > 0 ? "All online" : "Live from daemon"} />
        <Stat label="Memory allocated" value={formatMegabytes(memory)} hint="Sum of server limits" />
        <Stat label="Disk allocated" value={formatMegabytes(disk)} hint="Sum of server limits" />
      </div>

      <div className="mt-8 mb-3 flex items-center justify-between">
        <h2 className="text-[11px] font-medium uppercase tracking-[0.12em] text-neutral-600">Your servers</h2>
        {servers.isFetching ? <span className="text-[10px] text-neutral-700">Refreshing…</span> : null}
      </div>

      {servers.isLoading ? (
        <Card>
          <LoadingTable rows={4} columns={3} />
        </Card>
      ) : list.length === 0 ? (
        <EmptyState
          icon={<ServerIcon className="h-7 w-7" />}
          title="No servers yet"
          description={
            permissions.admin
              ? "Create a server from the admin panel and it will appear here with live console access."
              : "Ask an administrator to assign a server to your account."
          }
          action={
            permissions.admin ? (
              <Link to="/admin/servers?new=1" className={buttonVariants({ size: "sm" })}>
                Create your first server
              </Link>
            ) : undefined
          }
        />
      ) : (
        <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
          {list.map((server) => {
            const stats = utilization.data?.[server.uuid];
            return (
              <Link key={server.uuid} to={`/servers/${server.uuid}`} className="group">
                <Card className="h-full transition-colors group-hover:border-neutral-700">
                  <CardContent className="space-y-3.5 p-4">
                    <div className="flex items-start justify-between gap-2">
                      <div className="flex min-w-0 items-center gap-2.5">
                        <span className="flex h-8 w-8 shrink-0 items-center justify-center rounded border border-neutral-800 bg-neutral-900">
                          <ServerIcon className="h-3.5 w-3.5 text-neutral-400" />
                        </span>
                        <div className="min-w-0">
                          <div className="truncate text-[13px] font-medium text-neutral-100">{server.name}</div>
                          <div className="truncate text-[10.5px] text-neutral-600">
                            {server.node.name} · {server.egg.name}
                          </div>
                        </div>
                      </div>
                      <div className="flex shrink-0 flex-col items-end gap-1">
                        <StatusBadge status={server.suspended ? "suspended" : server.status} />
                        <ArrowUpRight className="h-3 w-3 text-neutral-800 transition-colors group-hover:text-neutral-500" />
                      </div>
                    </div>

                    <div className="flex items-center justify-between rounded border border-neutral-900 bg-neutral-950/60 px-2.5 py-1.5">
                      <span className="font-mono text-[11px] text-neutral-400">
                        {serverAddress(server.allocation.ip, server.allocation.port)}
                      </span>
                      <span className="text-[10px] uppercase tracking-[0.08em] text-neutral-700">
                        {server.uuid_short}
                      </span>
                    </div>

                    <div className="space-y-2.5">
                      <Meter
                        label="CPU"
                        value={stats?.cpu_percent ?? 0}
                        total={100}
                        detail={`${(stats?.cpu_percent ?? 0).toFixed(0)}%`}
                      />
                      <Meter
                        label="Memory"
                        value={stats?.memory_bytes ?? 0}
                        total={Math.max(server.limits.memory_mb * 1024 * 1024, 1)}
                        detail={
                          server.limits.memory_mb > 0
                            ? `${formatBytes(stats?.memory_bytes ?? 0)} / ${formatMegabytes(server.limits.memory_mb)}`
                            : formatBytes(stats?.memory_bytes ?? 0)
                        }
                      />
                      <Meter
                        label="Disk"
                        value={stats?.disk_bytes ?? 0}
                        total={Math.max(server.limits.disk_mb * 1024 * 1024, 1)}
                        detail={
                          server.limits.disk_mb > 0
                            ? `${formatBytes(stats?.disk_bytes ?? 0)} / ${formatMegabytes(server.limits.disk_mb)}`
                            : formatBytes(stats?.disk_bytes ?? 0)
                        }
                      />
                    </div>

                    {stats?.uptime_seconds ? (
                      <div className="text-[10px] text-neutral-600">
                        Uptime {Math.floor(stats.uptime_seconds / 3600)}h{" "}
                        {Math.floor((stats.uptime_seconds % 3600) / 60)}m
                      </div>
                    ) : server.install_status !== "success" ? (
                      <div className="text-[10px] text-amber-500">Installation {server.install_status}</div>
                    ) : (
                      <div className="text-[10px] text-neutral-700">No live telemetry</div>
                    )}
                  </CardContent>
                </Card>
              </Link>
            );
          })}
        </div>
      )}
    </div>
  );
}
