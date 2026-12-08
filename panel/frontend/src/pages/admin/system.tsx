import { useState, type ReactNode } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Activity,
  Database,
  HardDrive,
  RefreshCw,
  RotateCw,
  Server,
  Trash2,
  Users,
  Wrench,
} from "lucide-react";
import { toast } from "sonner";
import { ApiError } from "@/lib/api";
import { systemApi } from "@/lib/features/system";
import type { Job } from "@/lib/features/system";
import { cn, formatDateTime, formatDuration, formatRelative } from "@/lib/utils";
import { useAuthStore } from "@/stores/auth";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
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
  EmptyState,
  ErrorNotice,
  LoadingTable,
  PageHeader,
  Pagination,
  Stat,
  StatusBadge,
} from "@/components/common";

const jobStatuses = ["all", "pending", "running", "completed", "failed"] as const;

export default function AdminSystemPage() {
  const queryClient = useQueryClient();
  const isRoot = useAuthStore((state) => state.user?.root_admin ?? false);
  const [jobStatus, setJobStatus] = useState<string>("all");
  const [page, setPage] = useState(1);

  const status = useQuery({
    queryKey: ["admin-system"],
    queryFn: async () => (await systemApi.status()).data,
    refetchInterval: 30_000,
  });

  const jobs = useQuery({
    queryKey: ["admin-jobs", jobStatus, page],
    queryFn: async () =>
      systemApi.jobs({
        status: jobStatus === "all" ? undefined : jobStatus,
        page,
        per_page: 20,
      }),
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["admin-system"] });
    void queryClient.invalidateQueries({ queryKey: ["admin-jobs"] });
  };

  const retry = useMutation({
    mutationFn: (id: number) => systemApi.retryJob(id),
    onSuccess: () => {
      toast.success("Job requeued");
      invalidate();
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Unable to retry the job"),
  });

  const purge = useMutation({
    mutationFn: (target: "completed" | "failed") => systemApi.purgeJobs(target),
    onSuccess: (result) => {
      toast.success(
        `Removed ${result.data.removed} ${result.data.removed === 1 ? "job" : "jobs"}`,
      );
      invalidate();
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Unable to purge jobs"),
  });

  const data = status.data;
  const list = jobs.data?.data ?? [];
  const meta = jobs.data?.meta;

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="System status"
        description="Panel health, node reachability and the durable job queue in one place."
        actions={
          <>
            {data?.maintenance_mode ? <Badge variant="warning">Maintenance mode</Badge> : null}
            <Button
              variant="secondary"
              size="sm"
              onClick={() => {
                void status.refetch();
                void jobs.refetch();
              }}
              disabled={status.isFetching}
            >
              <RefreshCw className={cn("h-3.5 w-3.5", status.isFetching && "animate-spin")} />
              Refresh
            </Button>
          </>
        }
      />

      {status.error ? (
        <ErrorNotice
          message={
            status.error instanceof Error ? status.error.message : "Unable to load system status"
          }
        />
      ) : null}

      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Stat
          label="Panel version"
          value={data ? `v${data.version}` : "—"}
          hint={data ? formatDuration(data.uptime_seconds) + " uptime" : "Loading…"}
        />
        <Stat
          label="Database"
          value={data ? (data.database.ok ? "Online" : "Degraded") : "—"}
          hint={data ? `${data.database.latency_ms} ms round trip` : "Loading…"}
        />
        <Stat
          label="Cache driver"
          value={data ? (data.cache.redis_connected ? "Redis" : "In-process") : "—"}
          hint={data?.cache.redis_connected ? "Shared cache enabled" : "Single instance only"}
        />
        <Stat
          label="Active sessions"
          value={data?.counts.active_sessions ?? "—"}
          hint={data ? `${data.counts.users} accounts` : "Loading…"}
        />
      </div>

      <div className="mt-3 grid grid-cols-2 gap-3 lg:grid-cols-4">
        <MiniStat icon={<Server className="h-3.5 w-3.5" />} label="Servers" value={data?.counts.servers} />
        <MiniStat icon={<HardDrive className="h-3.5 w-3.5" />} label="Nodes" value={data?.counts.nodes} />
        <MiniStat icon={<Activity className="h-3.5 w-3.5" />} label="Jobs pending" value={data?.jobs.pending} />
        <MiniStat icon={<Users className="h-3.5 w-3.5" />} label="Jobs failed" value={data?.jobs.failed} />
      </div>

      <div className="mt-8 mb-3 flex items-center justify-between">
        <h2 className="text-[11px] font-medium uppercase tracking-[0.12em] text-neutral-600">
          Node fleet
        </h2>
        <span className="text-[10px] text-neutral-700">
          Probed live with a three second timeout
        </span>
      </div>

      <Card>
        {status.isLoading ? (
          <LoadingTable rows={3} columns={5} />
        ) : (data?.nodes.length ?? 0) === 0 ? (
          <EmptyState
            icon={<Wrench className="h-7 w-7" />}
            title="No nodes configured"
            description="Add a node to start scheduling servers."
          />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Node</TableHead>
                <TableHead>State</TableHead>
                <TableHead>Latency</TableHead>
                <TableHead>Daemon</TableHead>
                <TableHead>Last seen</TableHead>
                <TableHead>Servers</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {(data?.nodes ?? []).map((node) => (
                <TableRow key={node.id}>
                  <TableCell>
                    <div className="text-[12px] text-neutral-200">{node.name}</div>
                    <div className="font-mono text-[10px] text-neutral-600">{node.fqdn}</div>
                  </TableCell>
                  <TableCell>
                    <div className="flex flex-wrap items-center gap-1">
                      {node.reachable ? (
                        <StatusBadge status="online" />
                      ) : node.probed ? (
                        <Badge variant="danger">Unreachable</Badge>
                      ) : (
                        <Badge variant="muted">Not probed</Badge>
                      )}
                      {node.maintenance ? <Badge variant="warning">Maintenance</Badge> : null}
                    </div>
                  </TableCell>
                  <TableCell>
                    <span className="tabular text-[11.5px] text-neutral-400">
                      {node.latency_ms === null ? "—" : `${node.latency_ms} ms`}
                    </span>
                  </TableCell>
                  <TableCell>
                    <span className="font-mono text-[10.5px] text-neutral-500">
                      {node.daemon_version ?? "unknown"}
                    </span>
                  </TableCell>
                  <TableCell>
                    <div className="text-[11px] text-neutral-400">{formatRelative(node.last_seen_at)}</div>
                    <div className="text-[10px] text-neutral-700">{formatDateTime(node.last_seen_at)}</div>
                  </TableCell>
                  <TableCell>
                    <span className="tabular text-[11.5px] text-neutral-300">
                      {node.online_servers} / {node.servers}
                    </span>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Card>

      <div className="mt-8 mb-3 flex items-center justify-between gap-3">
        <h2 className="text-[11px] font-medium uppercase tracking-[0.12em] text-neutral-600">
          Job queue
        </h2>
        <div className="flex items-center gap-1.5">
          {isRoot ? (
            <>
              <ConfirmDialog
                title="Purge completed jobs"
                description="Delete completed jobs older than seven days. Running and pending work is untouched."
                confirmLabel="Purge completed"
                pending={purge.isPending}
                onConfirm={() => purge.mutate("completed")}
                trigger={
                  <Button variant="ghost" size="sm" className="h-7 px-2 text-[10.5px]">
                    <Trash2 className="h-3 w-3" /> Purge completed
                  </Button>
                }
              />
              <ConfirmDialog
                title="Purge failed jobs"
                description="Delete failed jobs older than seven days. You will lose their error history."
                confirmLabel="Purge failed"
                pending={purge.isPending}
                onConfirm={() => purge.mutate("failed")}
                trigger={
                  <Button variant="ghost" size="sm" className="h-7 px-2 text-[10.5px]">
                    <Trash2 className="h-3 w-3" /> Purge failed
                  </Button>
                }
              />
            </>
          ) : null}
          <Select
            value={jobStatus}
            onValueChange={(value) => {
              setJobStatus(value);
              setPage(1);
            }}
          >
            <SelectTrigger className="h-7 w-[130px] text-[11px]">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {jobStatuses.map((value) => (
                <SelectItem key={value} value={value}>
                  {value === "all" ? "All statuses" : value}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
      </div>

      <Card>
        {jobs.isLoading ? (
          <LoadingTable rows={5} columns={5} />
        ) : jobs.error ? (
          <div className="p-3">
            <ErrorNotice
              message={jobs.error instanceof Error ? jobs.error.message : "Unable to load jobs"}
            />
          </div>
        ) : list.length === 0 ? (
          <EmptyState
            icon={<RotateCw className="h-7 w-7" />}
            title="No jobs"
            description="Installations, backups and transfers are queued here while they run."
          />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Job</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Attempts</TableHead>
                <TableHead>Updated</TableHead>
                <TableHead className="text-right">Actions</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((job) => (
                <JobRow key={job.id} job={job} canRetry={isRoot} onRetry={() => retry.mutate(job.id)} pending={retry.isPending} />
              ))}
            </TableBody>
          </Table>
        )}
        {meta ? (
          <Pagination page={meta.page} pages={meta.pages} total={meta.total} onPage={setPage} />
        ) : null}
      </Card>

      <div className="mt-3 flex items-start gap-2 rounded-md border border-neutral-900 bg-neutral-950/40 px-3 py-2 text-[10.5px] leading-relaxed text-neutral-600">
        <Database className="mt-0.5 h-3 w-3 shrink-0" />
        <span>
          Jobs are claimed by the panel worker within seconds of being queued. A failed job keeps
          its last error until it is retried or purged.
        </span>
      </div>
    </div>
  );
}

function JobRow({
  job,
  canRetry,
  onRetry,
  pending,
}: {
  job: Job;
  canRetry: boolean;
  onRetry: () => void;
  pending: boolean;
}) {
  const tone =
    job.status === "failed"
      ? "danger"
      : job.status === "running"
        ? "info"
        : job.status === "completed"
          ? "success"
          : "outline";
  return (
    <TableRow>
      <TableCell>
        <div className="font-mono text-[11px] text-neutral-300">
          #{job.id} · {job.kind}
        </div>
        {job.error ? (
          <div className="max-w-[420px] truncate text-[10px] text-red-400" title={job.error}>
            {job.error}
          </div>
        ) : null}
      </TableCell>
      <TableCell>
        <Badge variant={tone}>{job.status}</Badge>
      </TableCell>
      <TableCell>
        <span className="tabular text-[11.5px] text-neutral-400">{job.attempts}</span>
      </TableCell>
      <TableCell>
        <div className="text-[11px] text-neutral-400">{formatRelative(job.updated_at)}</div>
        <div className="text-[10px] text-neutral-700">{formatDateTime(job.updated_at)}</div>
      </TableCell>
      <TableCell className="text-right">
        {canRetry && job.status === "failed" ? (
          <Button variant="secondary" size="sm" className="h-7" disabled={pending} onClick={onRetry}>
            <RotateCw className="h-3 w-3" /> Retry
          </Button>
        ) : (
          <span className="text-[10px] text-neutral-700">—</span>
        )}
      </TableCell>
    </TableRow>
  );
}

function MiniStat({
  icon,
  label,
  value,
}: {
  icon: ReactNode;
  label: string;
  value: number | undefined;
}) {
  return (
    <div className="flex items-center gap-2.5 rounded-md border border-neutral-900 bg-neutral-950/30 px-3 py-2">
      <span className="text-neutral-600">{icon}</span>
      <div>
        <div className="text-[9px] uppercase tracking-[0.1em] text-neutral-600">{label}</div>
        <div className="tabular text-[13px] text-neutral-200">{value ?? "—"}</div>
      </div>
    </div>
  );
}
