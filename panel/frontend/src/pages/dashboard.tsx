import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowUpRight, Plus, Search, Server as ServerIcon, Star, TriangleAlert } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { cn, formatBytes, formatMegabytes, serverAddress } from "@/lib/utils";
import { useAuthStore } from "@/stores/auth";
import { buttonVariants } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Meter, EmptyState, PageHeader, Stat, StatusBadge, LoadingTable } from "@/components/common";

type StatusFilter = "all" | "running" | "offline" | "suspended" | "favorites";
type SortMode = "name" | "status" | "newest" | "oldest";

export default function DashboardPage() {
  const user = useAuthStore((state) => state.user);
  const permissions = useAuthStore((state) => state.permissions);
  const queryClient = useQueryClient();

  const [search, setSearch] = useState("");
  const [statusFilter, setStatusFilter] = useState<StatusFilter>("all");
  const [tagFilter, setTagFilter] = useState<string>("all");
  const [sort, setSort] = useState<SortMode>("name");

  const servers = useQuery({
    queryKey: ["servers"],
    queryFn: async () => (await api.client.servers()).data,
  });

  const extras = useQuery({
    queryKey: ["server-extras"],
    queryFn: async () => (await api.client.serverExtras()).data,
  });

  const utilization = useQuery({
    queryKey: ["utilization"],
    queryFn: async () => (await api.client.utilization()).data,
    refetchInterval: 8_000,
    enabled: (servers.data?.length ?? 0) > 0,
  });

  const favorite = useMutation({
    mutationFn: async ({ uuid, fav }: { uuid: string; fav: boolean }) => {
      if (fav) await api.client.unfavorite(uuid);
      else await api.client.favorite(uuid);
    },
    onSuccess: () => void queryClient.invalidateQueries({ queryKey: ["server-extras"] }),
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Unable to update favorite"),
  });

  const list = servers.data ?? [];
  const extraMap = extras.data ?? {};
  const allTags = useMemo(() => {
    const tags = new Set<string>();
    for (const entry of Object.values(extraMap)) {
      for (const tag of entry.tags) tags.add(tag);
    }
    return Array.from(tags).sort();
  }, [extraMap]);

  const visible = useMemo(() => {
    const needle = search.trim().toLowerCase();
    const filtered = list.filter((server) => {
      const extra = extraMap[server.uuid];
      if (needle) {
        const haystack =
          `${server.name} ${server.node.name} ${server.egg.name} ${(extra?.tags ?? []).join(" ")}`.toLowerCase();
        if (!haystack.includes(needle)) return false;
      }
      if (statusFilter === "favorites" && !extra?.favorite) return false;
      if (statusFilter === "suspended" && !server.suspended) return false;
      if (statusFilter === "running" && server.status !== "running") return false;
      if (statusFilter === "offline" && (server.status === "running" || server.suspended)) {
        return false;
      }
      if (tagFilter !== "all" && !(extra?.tags ?? []).includes(tagFilter)) return false;
      return true;
    });
    const sorted = [...filtered];
    switch (sort) {
      case "name":
        sorted.sort((a, b) => a.name.localeCompare(b.name));
        break;
      case "status":
        sorted.sort((a, b) => a.status.localeCompare(b.status) || a.name.localeCompare(b.name));
        break;
      case "newest":
        sorted.sort((a, b) => b.created_at.localeCompare(a.created_at));
        break;
      case "oldest":
        sorted.sort((a, b) => a.created_at.localeCompare(b.created_at));
        break;
    }
    // Favorites always float to the top within the chosen ordering.
    sorted.sort(
      (a, b) =>
        Number(extraMap[b.uuid]?.favorite ?? false) - Number(extraMap[a.uuid]?.favorite ?? false),
    );
    return sorted;
  }, [list, extraMap, search, statusFilter, tagFilter, sort]);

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

      {list.length > 0 ? (
        <div className="mb-4 flex flex-col gap-2 sm:flex-row sm:flex-wrap sm:items-center">
          <div className="relative w-full sm:max-w-xs">
            <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-neutral-600" />
            <Input
              data-global-search
              value={search}
              onChange={(event) => setSearch(event.target.value)}
              placeholder="Search servers, nodes, tags…  ( / )"
              className="pl-8"
            />
          </div>
          <Select value={statusFilter} onValueChange={(value) => setStatusFilter(value as StatusFilter)}>
            <SelectTrigger className="h-9 w-full text-xs sm:w-[150px]">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">All statuses</SelectItem>
              <SelectItem value="running">Running</SelectItem>
              <SelectItem value="offline">Not running</SelectItem>
              <SelectItem value="suspended">Suspended</SelectItem>
              <SelectItem value="favorites">Favorites</SelectItem>
            </SelectContent>
          </Select>
          <Select value={tagFilter} onValueChange={setTagFilter}>
            <SelectTrigger className="h-9 w-full text-xs sm:w-[150px]">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">All tags</SelectItem>
              {allTags.map((tag) => (
                <SelectItem key={tag} value={tag}>
                  {tag}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Select value={sort} onValueChange={(value) => setSort(value as SortMode)}>
            <SelectTrigger className="h-9 w-full text-xs sm:w-[150px]">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="name">Sort: name</SelectItem>
              <SelectItem value="status">Sort: status</SelectItem>
              <SelectItem value="newest">Sort: newest</SelectItem>
              <SelectItem value="oldest">Sort: oldest</SelectItem>
            </SelectContent>
          </Select>
          <span className="text-[11px] text-neutral-600">
            {visible.length} of {list.length} shown
          </span>
        </div>
      ) : null}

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
      ) : visible.length === 0 ? (
        <EmptyState
          icon={<Search className="h-7 w-7" />}
          title="No servers match"
          description="Adjust the search or filters to see more of your servers."
        />
      ) : (
        <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
          {visible.map((server) => {
            const stats = utilization.data?.[server.uuid];
            const extra = extraMap[server.uuid];
            const isFavorite = extra?.favorite ?? false;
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
                      <div className="flex shrink-0 items-start gap-1.5">
                        <button
                          type="button"
                          aria-label={isFavorite ? `Unfavorite ${server.name}` : `Favorite ${server.name}`}
                          title={isFavorite ? "Remove from favorites" : "Add to favorites"}
                          className="rounded p-0.5 transition-colors hover:bg-neutral-900"
                          onClick={(event) => {
                            event.preventDefault();
                            event.stopPropagation();
                            favorite.mutate({ uuid: server.uuid, fav: isFavorite });
                          }}
                        >
                          <Star
                            className={cn(
                              "h-3.5 w-3.5",
                              isFavorite ? "fill-amber-400 text-amber-400" : "text-neutral-700 hover:text-neutral-400",
                            )}
                          />
                        </button>
                        <div className="flex flex-col items-end gap-1">
                          <StatusBadge status={server.suspended ? "suspended" : server.status} />
                          <ArrowUpRight className="h-3 w-3 text-neutral-800 transition-colors group-hover:text-neutral-500" />
                        </div>
                      </div>
                    </div>

                    {server.suspended ? (
                      <div className="flex items-start gap-1.5 rounded border border-red-900/60 bg-red-950/20 px-2.5 py-1.5 text-[10.5px] leading-relaxed text-red-300">
                        <TriangleAlert className="mt-0.5 h-3 w-3 shrink-0" />
                        <span>
                          Suspended by an administrator.
                          {extra?.suspension_reason ? ` Reason: ${extra.suspension_reason}` : ""}
                        </span>
                      </div>
                    ) : null}

                    <div className="flex items-center justify-between rounded border border-neutral-900 bg-neutral-950/60 px-2.5 py-1.5">
                      <span className="font-mono text-[11px] text-neutral-400">
                        {serverAddress(server.allocation.ip, server.allocation.port)}
                      </span>
                      <span className="text-[10px] uppercase tracking-[0.08em] text-neutral-700">
                        {server.uuid_short}
                      </span>
                    </div>

                    {(extra?.tags.length ?? 0) > 0 ? (
                      <div className="flex flex-wrap gap-1">
                        {extra?.tags.map((tag) => (
                          <button
                            key={tag}
                            type="button"
                            onClick={(event) => {
                              event.preventDefault();
                              event.stopPropagation();
                              setTagFilter(tag);
                            }}
                            className="rounded-full border border-neutral-800 bg-neutral-950 px-2 py-0.5 text-[10px] text-neutral-400 transition-colors hover:border-neutral-600 hover:text-neutral-200"
                          >
                            {tag}
                          </button>
                        ))}
                      </div>
                    ) : null}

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
