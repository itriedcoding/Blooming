import { useState } from "react";
import { Link, NavLink, Outlet, useOutletContext, useParams } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Archive,
  ArrowLeft,
  CalendarClock,
  Database,
  FolderOpen,
  Gauge,
  History,
  Network,
  Play,
  RotateCw,
  Settings,
  SlidersHorizontal,
  Square,
  Terminal as TerminalIcon,
  Timer,
  Users,
  TriangleAlert,
  Webhook,
  Zap,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { cn, serverAddress } from "@/lib/utils";
import type { ServerDetail, Utilization } from "@/lib/types";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Badge } from "@/components/ui/badge";
import { StatusBadge, ErrorNotice, Spinner } from "@/components/common";
import { Skeleton } from "@/components/ui/skeleton";

export interface ServerOutletContext {
  server: ServerDetail;
  utilization: Utilization | undefined;
  can: (permission: string) => boolean;
}

export function useServer(): ServerOutletContext {
  return useOutletContext<ServerOutletContext>();
}

const tabs = [
  { to: "console", label: "Console", icon: TerminalIcon, permission: "control.console" },
  { to: "files", label: "Files", icon: FolderOpen, permission: "file.read" },
  { to: "startup", label: "Startup", icon: SlidersHorizontal, permission: "startup.read" },
  { to: "backups", label: "Backups", icon: Archive, permission: "backup.read" },
  { to: "schedules", label: "Schedules", icon: CalendarClock, permission: "schedule.read" },
  { to: "network", label: "Network", icon: Network, permission: "allocation.read" },
  { to: "databases", label: "Databases", icon: Database, permission: "database.read" },
  { to: "insights", label: "Insights", icon: Gauge, permission: "insight.read" },
  { to: "automation", label: "Automation", icon: Timer, permission: "snippet.read" },
  { to: "webhooks", label: "Webhooks", icon: Webhook, permission: "webhook.read" },
  { to: "activity", label: "Activity", icon: History, permission: "activity.read" },
  { to: "subusers", label: "Subusers", icon: Users, permission: "user.read" },
  { to: "settings", label: "Settings", icon: Settings, permission: "settings.rename" },
];

const powerActions = [
  { action: "start" as const, label: "Start", icon: Play, permission: "control.start" },
  { action: "restart" as const, label: "Restart", icon: RotateCw, permission: "control.restart" },
  { action: "stop" as const, label: "Stop", icon: Square, permission: "control.stop" },
  { action: "kill" as const, label: "Kill", icon: Zap, permission: "control.kill" },
];

export default function ServerLayout() {
  const { uuid = "" } = useParams();
  const queryClient = useQueryClient();
  const [pending, setPending] = useState<string | null>(null);

  const server = useQuery({
    queryKey: ["server", uuid],
    queryFn: async () => (await api.client.server(uuid)).data,
    enabled: Boolean(uuid),
    refetchInterval: (query) => {
      const status = query.state.data?.install_status;
      return status === "pending" || status === "installing" ? 3_000 : false;
    },
  });

  const utilization = useQuery({
    queryKey: ["server-util", uuid],
    queryFn: async () => (await api.client.utilizationOne(uuid)).data,
    refetchInterval: 5_000,
    enabled: Boolean(uuid) && server.data?.install_status === "success" && !server.data?.suspended,
  });

  const extras = useQuery({
    queryKey: ["server-extras"],
    queryFn: async () => (await api.client.serverExtras()).data,
    enabled: Boolean(uuid) && Boolean(server.data?.suspended),
  });

  const power = useMutation({
    mutationFn: (action: "start" | "stop" | "restart" | "kill") => api.client.power(uuid, action),
    onSuccess: (_result, action) => {
      toast.success(`${action.charAt(0).toUpperCase()}${action.slice(1)} signal sent`);
      void queryClient.invalidateQueries({ queryKey: ["server", uuid] });
      void queryClient.invalidateQueries({ queryKey: ["servers"] });
    },
    onError: (error) => {
      toast.error(error instanceof ApiError ? error.message : "Power action failed");
    },
    onSettled: () => setPending(null),
  });

  if (server.isLoading) {
    return (
      <div className="space-y-5">
        <Skeleton className="h-4 w-24" />
        <Skeleton className="h-16 w-full max-w-xl" />
        <Skeleton className="h-9 w-full" />
        <Skeleton className="h-64 w-full" />
      </div>
    );
  }

  if (server.isError || !server.data) {
    return (
      <div className="space-y-4">
        <Link to="/" className="inline-flex items-center gap-1.5 text-[11px] text-neutral-500 hover:text-neutral-200">
          <ArrowLeft className="h-3 w-3" /> Back to overview
        </Link>
        <ErrorNotice
          message={
            server.error instanceof ApiError ? server.error.message : "This server could not be loaded."
          }
        />
      </div>
    );
  }

  const detail = server.data;
  const can = (permission: string) => detail.permissions.includes(permission);
  const installing = detail.install_status !== "success";
  const locked = detail.suspended || installing;
  const context: ServerOutletContext = {
    server: detail,
    utilization: utilization.data,
    can,
  };

  return (
    <div>
      <Link to="/" className="inline-flex items-center gap-1.5 text-[11px] text-neutral-500 transition-colors hover:text-neutral-200">
        <ArrowLeft className="h-3 w-3" /> All servers
      </Link>

      <div className="mt-3 flex flex-col gap-4 lg:flex-row lg:items-start lg:justify-between">
        <div className="flex min-w-0 items-start gap-3">
          <span className="mt-0.5 flex h-10 w-10 shrink-0 items-center justify-center rounded-md border border-neutral-800 bg-neutral-900">
            <TerminalIcon className="h-4 w-4 text-neutral-400" />
          </span>
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <h1 className="truncate text-[21px] font-medium tracking-tight text-neutral-50">{detail.name}</h1>
              <StatusBadge status={detail.suspended ? "suspended" : detail.status} />
              {installing ? <StatusBadge status={detail.install_status} /> : null}
            </div>
            <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-[11px] text-neutral-500">
              <span>{detail.node.name}</span>
              <span className="text-neutral-800">/</span>
              <span>{detail.egg.name}</span>
              <span className="text-neutral-800">/</span>
              <span className="font-mono text-neutral-400">
                {serverAddress(detail.allocation.ip, detail.allocation.port)}
              </span>
              <span className="text-neutral-800">/</span>
              <span className="font-mono text-neutral-600">{detail.uuid_short}</span>
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {powerActions.map((item) => {
            if (!can(item.permission)) return null;
            const isStart = item.action === "start";
            const isRunning = detail.status === "running" || detail.status === "starting";
            const disabled =
              locked || pending !== null || (isStart ? isRunning : !isRunning);
            return (
              <Button
                key={item.action}
                size="sm"
                variant={item.action === "kill" ? "destructive-outline" : "secondary"}
                disabled={disabled}
                onClick={() => {
                  setPending(item.action);
                  power.mutate(item.action);
                }}
                title={item.label}
              >
                {pending === item.action ? <Spinner /> : <item.icon className="h-3.5 w-3.5" />}
                {item.label}
              </Button>
            );
          })}
        </div>
      </div>

      {detail.suspended ? (
        <div className="mt-4 flex items-start gap-2 rounded-md border border-red-900/60 bg-red-950/20 px-3 py-2.5 text-xs text-red-300">
          <TriangleAlert className="mt-0.5 h-3.5 w-3.5 shrink-0" />
          <span>
            This server is suspended. Power, file and console actions are disabled.
            {extras.data?.[uuid]?.suspension_reason ? (
              <>
                {" "}
                Reason given by the administrator:{" "}
                <span className="font-medium text-red-200">
                  {extras.data[uuid]?.suspension_reason}
                </span>
              </>
            ) : null}
          </span>
        </div>
      ) : null}

      {installing ? (
        <div className="mt-4 flex flex-col gap-2 rounded-md border border-neutral-800 bg-neutral-950/60 px-3 py-2.5 sm:flex-row sm:items-center sm:justify-between">
          <div className="flex items-start gap-2 text-xs text-neutral-400">
            {detail.install_status === "failed" ? (
              <TriangleAlert className="mt-0.5 h-3.5 w-3.5 shrink-0 text-red-400" />
            ) : (
              <Spinner className="mt-0.5" />
            )}
            <span>
              {detail.install_status === "failed"
                ? "The install script failed. Review the log, then reinstall from the admin panel."
                : "The install script is running. The console unlocks when it finishes."}
            </span>
          </div>
          <Dialog>
            <DialogTrigger asChild>
              <Button size="sm" variant="secondary">
                View install log
              </Button>
            </DialogTrigger>
            <DialogContent className="max-w-2xl">
              <DialogHeader>
                <DialogTitle>Install log</DialogTitle>
                <DialogDescription>
                  Output captured from the egg installation container for {detail.name}.
                </DialogDescription>
              </DialogHeader>
              <pre className="max-h-[420px] overflow-auto rounded border border-neutral-800 bg-neutral-950/70 p-3 font-mono text-[11px] leading-relaxed text-neutral-400">
                {detail.install_log || "No install output has been recorded yet."}
              </pre>
              <DialogFooter>
                <Badge variant={detail.install_status === "failed" ? "danger" : "info"}>
                  {detail.install_status}
                </Badge>
              </DialogFooter>
            </DialogContent>
          </Dialog>
        </div>
      ) : null}

      <nav className="no-scrollbar mt-5 flex gap-1 overflow-x-auto border-b border-neutral-900">
        {tabs.map((tab) =>
          can(tab.permission) ? (
            <NavLink
              key={tab.to}
              to={tab.to}
              className={({ isActive }) =>
                cn(
                  "flex items-center gap-2 whitespace-nowrap border-b-2 px-3 py-2.5 text-[12px] transition-colors",
                  isActive
                    ? "border-primary text-primary"
                    : "border-transparent text-neutral-500 hover:text-neutral-200",
                )
              }
            >
              <tab.icon className="h-3.5 w-3.5" />
              {tab.label}
            </NavLink>
          ) : null,
        )}
      </nav>

      <div className="pt-5">
        <Outlet context={context} />
      </div>
    </div>
  );
}
