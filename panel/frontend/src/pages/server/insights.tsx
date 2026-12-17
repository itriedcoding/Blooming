import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Activity,
  AlertTriangle,
  BellRing,
  CheckCircle2,
  Download,
  HeartPulse,
  RefreshCw,
  ShieldCheck,
  Trash2,
  XCircle,
} from "lucide-react";
import { toast } from "sonner";
import { ApiError } from "@/lib/api";
import { dataApi, downloadUrl } from "@/lib/features/data";
import { cn, formatBytes, formatPercent, formatRelative } from "@/lib/utils";
import {
  insightsApi,
  type AlertEvent,
  type AlertMetric,
  type AlertRule,
  type HealthCheck,
  type InsightRange,
} from "@/lib/features/insights";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Switch } from "@/components/ui/switch";
import { EmptyState, Stat } from "@/components/common";
import { useServer } from "./layout";

const ranges: { value: InsightRange; label: string }[] = [
  { value: "1h", label: "1h" },
  { value: "6h", label: "6h" },
  { value: "24h", label: "24h" },
  { value: "7d", label: "7d" },
];

const metricLabels: Record<AlertMetric, string> = {
  cpu: "CPU",
  memory: "Memory",
  disk: "Disk",
};

const defaultThreshold: Record<AlertMetric, number> = { cpu: 90, memory: 85, disk: 85 };

const rangeHours: Record<InsightRange, number> = { "1h": 1, "6h": 6, "24h": 24, "7d": 168 };

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "The monitoring request failed.";
}

function percentOf(value: number, limit: number): number {
  if (!limit || limit <= 0) return 0;
  return Math.min(100, Math.max(0, (value / limit) * 100));
}

export default function InsightsPage() {
  const { server, can } = useServer();
  const uuid = server.uuid;
  const [range, setRange] = useState<InsightRange>("1h");

  const history = useQuery({
    queryKey: ["insights", uuid, range],
    queryFn: async () => (await insightsApi.history(uuid, range)).data,
    enabled: Boolean(uuid),
    refetchInterval: 60_000,
  });

  const health = useQuery({
    queryKey: ["insights-health", uuid],
    queryFn: async () => (await insightsApi.health(uuid)).data,
    enabled: Boolean(uuid),
    refetchInterval: 120_000,
  });

  const alerts = useQuery({
    queryKey: ["insights-alerts", uuid],
    queryFn: async () => (await insightsApi.alerts(uuid)).data,
    enabled: Boolean(uuid),
    refetchInterval: 60_000,
  });

  const data = history.data;
  const summary = data?.summary;
  const limits = data?.limits;
  const samples = data?.samples ?? [];

  const cpuSeries = samples.map((sample) => ({
    at: sample.recorded_at,
    value: sample.cpu_percent,
  }));
  const memorySeries = samples.map((sample) => ({
    at: sample.recorded_at,
    value: percentOf(sample.memory_bytes, (limits?.memory_mb ?? 0) * 1024 * 1024),
  }));
  const diskSeries = samples.map((sample) => ({
    at: sample.recorded_at,
    value: percentOf(sample.disk_bytes, (limits?.disk_mb ?? 0) * 1024 * 1024),
  }));
  const peakMemory = summary?.memory_peak_bytes ?? 0;
  const peakDisk = summary?.disk_peak_bytes ?? 0;

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h2 className="text-sm font-medium text-neutral-100">Resource insights</h2>
          <p className="mt-0.5 text-xs text-neutral-500">
            Sampled every minute from the node daemon · retained for 7 days
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
        <Button
          variant="secondary"
          size="sm"
          onClick={() => downloadUrl(dataApi.metricsExportUrl(uuid, rangeHours[range]))}
        >
          <Download className="h-3.5 w-3.5" /> Export CSV
        </Button>
        <div className="flex items-center gap-1 rounded border border-neutral-900 p-0.5">
          {ranges.map((option) => (
            <button
              key={option.value}
              type="button"
              onClick={() => setRange(option.value)}
              className={cn(
                "rounded px-2.5 py-1 text-[11px] transition-colors",
                range === option.value
                  ? "bg-neutral-900 text-neutral-100"
                  : "text-neutral-500 hover:text-neutral-200",
              )}
            >
              {option.label}
            </button>
          ))}
          <Button
            variant="ghost"
            size="icon-sm"
            className="ml-0.5"
            aria-label="Refresh insights"
            onClick={() => {
              void history.refetch();
              void health.refetch();
              void alerts.refetch();
            }}
          >
            <RefreshCw className={cn("h-3.5 w-3.5", history.isFetching && "animate-spin")} />
          </Button>
        </div>
        </div>
      </div>

      {history.error ? (
        <div className="rounded border border-red-900/60 bg-red-950/20 px-3 py-2 text-xs text-red-300">
          {errorMessage(history.error)}
        </div>
      ) : null}

      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Stat
          label="CPU average"
          value={formatPercent(summary?.cpu_avg ?? 0, 1)}
          hint={`Peak ${formatPercent(summary?.cpu_peak ?? 0, 1)}`}
        />
        <Stat
          label="Memory peak"
          value={formatBytes(peakMemory)}
          hint={`Limit ${limits?.memory_mb ? formatBytes(limits.memory_mb * 1024 * 1024) : "unlimited"}`}
        />
        <Stat
          label="Disk peak"
          value={formatBytes(peakDisk)}
          hint={`Limit ${limits?.disk_mb ? formatBytes(limits.disk_mb * 1024 * 1024) : "unlimited"}`}
        />
        <Stat label="Samples" value={summary?.sample_count ?? 0} hint={`Window ${range}`} />
      </div>

      <div className="grid gap-3 xl:grid-cols-2">
        <ChartCard
          title="CPU"
          description="Percent of the assigned CPU limit"
          series={cpuSeries}
          tone="cpu"
          emptyLabel="No samples in this window yet. The sampler runs once a minute."
        />
        <ChartCard
          title="Memory"
          description="Percent of the memory limit"
          series={memorySeries}
          tone="memory"
          emptyLabel="No memory samples in this window yet."
        />
      </div>

      <ChartCard
        title="Disk"
        description="Percent of the disk limit"
        series={diskSeries}
        tone="disk"
        emptyLabel="No disk samples in this window yet."
      />

      <Card>
        <div className="flex flex-wrap items-center justify-between gap-2 border-b border-neutral-900 px-4 py-3">
          <div className="flex items-center gap-2">
            <HeartPulse className="h-3.5 w-3.5 text-neutral-500" />
            <span className="text-[13px] font-medium text-neutral-200">Health checks</span>
          </div>
          {health.data ? (
            <div className="flex items-center gap-2">
              <span className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">Score</span>
              <Badge
                variant={
                  health.data.score >= 85 ? "success" : health.data.score >= 60 ? "warning" : "danger"
                }
              >
                {health.data.score}%
              </Badge>
            </div>
          ) : null}
        </div>
        {health.isLoading ? (
          <div className="p-4 text-xs text-neutral-600">Running diagnostics…</div>
        ) : health.error ? (
          <div className="p-4 text-xs text-red-300">{errorMessage(health.error)}</div>
        ) : (
          <div className="divide-y divide-neutral-900">
            {(health.data?.checks ?? []).map((check) => (
              <HealthRow key={check.id} check={check} />
            ))}
          </div>
        )}
      </Card>

      <Card>
        <div className="flex items-center gap-2 border-b border-neutral-900 px-4 py-3">
          <BellRing className="h-3.5 w-3.5 text-neutral-500" />
          <span className="text-[13px] font-medium text-neutral-200">Alert rules</span>
          <span className="ml-auto text-[10px] text-neutral-600">
            Notifies the owner and appears below when a threshold is crossed
          </span>
        </div>
        <div className="divide-y divide-neutral-900">
          {(["cpu", "memory", "disk"] as AlertMetric[]).map((metric) => (
            <AlertRow
              key={metric}
              uuid={uuid}
              metric={metric}
              rule={alerts.data?.rules.find((rule) => rule.metric === metric) ?? null}
              canEdit={can("alert.update")}
            />
          ))}
        </div>
      </Card>

      <Card>
        <div className="flex items-center justify-between gap-2 border-b border-neutral-900 px-4 py-3">
          <div className="flex items-center gap-2">
            <Activity className="h-3.5 w-3.5 text-neutral-500" />
            <span className="text-[13px] font-medium text-neutral-200">Recent alerts</span>
          </div>
          <span className="text-[10px] text-neutral-600">
            {alerts.data?.events.length ?? 0} recorded
          </span>
        </div>
        {alerts.error ? (
          <div className="p-4 text-xs text-red-300">{errorMessage(alerts.error)}</div>
        ) : (alerts.data?.events.length ?? 0) === 0 ? (
          <EmptyState
            icon={<ShieldCheck className="h-7 w-7" />}
            title="No alerts recorded"
            description="Thresholds you enable above are evaluated every minute against live resource usage."
          />
        ) : (
          <div className="divide-y divide-neutral-900">
            {(alerts.data?.events ?? []).map((event) => (
              <AlertEventRow key={event.id} uuid={uuid} event={event} canEdit={can("alert.update")} />
            ))}
          </div>
        )}
      </Card>
    </div>
  );
}

function ChartCard({
  title,
  description,
  series,
  tone,
  emptyLabel,
}: {
  title: string;
  description: string;
  series: { at: string; value: number }[];
  tone: "cpu" | "memory" | "disk";
  emptyLabel: string;
}) {
  const stroke = {
    cpu: "stroke-sky-400",
    memory: "stroke-violet-400",
    disk: "stroke-emerald-400",
  }[tone];
  const fill = {
    cpu: "fill-sky-400/10",
    memory: "fill-violet-400/10",
    disk: "fill-emerald-400/10",
  }[tone];

  return (
    <Card className="flex flex-col">
      <div className="flex items-baseline justify-between gap-2 border-b border-neutral-900 px-4 py-3">
        <div>
          <div className="text-[13px] font-medium text-neutral-200">{title}</div>
          <div className="text-[10.5px] text-neutral-600">{description}</div>
        </div>
        <span className="font-mono text-[10px] text-neutral-600">
          {series.length > 0 ? formatRelative(series[series.length - 1]?.at) : "—"}
        </span>
      </div>
      <div className="p-4">
        {series.length === 0 ? (
          <div className="flex h-32 items-center justify-center rounded border border-dashed border-neutral-900 text-center text-[11px] text-neutral-600">
            {emptyLabel}
          </div>
        ) : (
          <PercentChart series={series} stroke={stroke} fill={fill} />
        )}
      </div>
    </Card>
  );
}

function PercentChart({
  series,
  stroke,
  fill,
}: {
  series: { at: string; value: number }[];
  stroke: string;
  fill: string;
}) {
  const width = 100;
  const height = 40;
  const points =
    series.length === 1
      ? [
          { x: 0, y: height - (Math.min(100, Math.max(0, series[0]!.value)) / 100) * height },
          { x: width, y: height - (Math.min(100, Math.max(0, series[0]!.value)) / 100) * height },
        ]
      : series.map((sample, index) => ({
          x: (index / (series.length - 1)) * width,
          y: height - (Math.min(100, Math.max(0, sample.value)) / 100) * height,
        }));

  const line = points
    .map((point, index) => `${index === 0 ? "M" : "L"}${point.x.toFixed(2)},${point.y.toFixed(2)}`)
    .join(" ");
  const area = `${line} L${width},${height} L0,${height} Z`;

  return (
    <div>
      <svg
        viewBox={`0 0 ${width} ${height}`}
        preserveAspectRatio="none"
        className="h-32 w-full"
        role="img"
        aria-label="Resource usage over time"
      >
        {[0.25, 0.5, 0.75].map((fraction) => (
          <line
            key={fraction}
            x1={0}
            x2={width}
            y1={height * fraction}
            y2={height * fraction}
            className="stroke-neutral-900"
            strokeWidth={0.3}
            vectorEffect="non-scaling-stroke"
          />
        ))}
        <path d={area} className={fill} />
        <path
          d={line}
          className={stroke}
          fill="none"
          strokeWidth={1.6}
          vectorEffect="non-scaling-stroke"
          strokeLinejoin="round"
          strokeLinecap="round"
        />
      </svg>
      <div className="mt-1 flex justify-between text-[9.5px] text-neutral-700">
        <span>{formatRelative(series[0]?.at)}</span>
        <span>100%</span>
        <span>{formatRelative(series[series.length - 1]?.at)}</span>
      </div>
    </div>
  );
}

function HealthRow({ check }: { check: HealthCheck }) {
  const icon =
    check.status === "pass" ? (
      <CheckCircle2 className="h-3.5 w-3.5 text-emerald-400" />
    ) : check.status === "warn" ? (
      <AlertTriangle className="h-3.5 w-3.5 text-amber-400" />
    ) : (
      <XCircle className="h-3.5 w-3.5 text-red-400" />
    );
  return (
    <div className="flex items-start gap-3 px-4 py-2.5">
      <span className="mt-0.5">{icon}</span>
      <div className="min-w-0 flex-1">
        <div className="text-[12px] text-neutral-200">{check.label}</div>
        <div className="text-[11px] text-neutral-500">{check.detail}</div>
      </div>
      <Badge variant={check.status === "pass" ? "success" : check.status === "warn" ? "warning" : "danger"}>
        {check.status}
      </Badge>
    </div>
  );
}

function AlertRow({
  uuid,
  metric,
  rule,
  canEdit,
}: {
  uuid: string;
  metric: AlertMetric;
  rule: AlertRule | null;
  canEdit: boolean;
}) {
  const queryClient = useQueryClient();
  const [threshold, setThreshold] = useState(rule?.threshold ?? defaultThreshold[metric]);
  const [enabled, setEnabled] = useState(rule?.enabled ?? false);

  useEffect(() => {
    setThreshold(rule?.threshold ?? defaultThreshold[metric]);
    setEnabled(rule?.enabled ?? false);
  }, [rule?.threshold, rule?.enabled, metric]);

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["insights-alerts", uuid] });
  };

  const save = useMutation({
    mutationFn: () => insightsApi.saveAlert(uuid, metric, { threshold, enabled }),
    onSuccess: () => {
      toast.success(`${metricLabels[metric]} alert saved`);
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const remove = useMutation({
    mutationFn: () => insightsApi.deleteAlert(uuid, metric),
    onSuccess: () => {
      toast.success(`${metricLabels[metric]} alert removed`);
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const dirty =
    (rule?.threshold ?? defaultThreshold[metric]) !== threshold || (rule?.enabled ?? false) !== enabled;

  return (
    <div className="flex flex-wrap items-center gap-3 px-4 py-3">
      <div className="w-24">
        <div className="text-[12px] text-neutral-200">{metricLabels[metric]}</div>
        <div className="text-[10px] text-neutral-600">
          {rule?.last_triggered_at ? `Fired ${formatRelative(rule.last_triggered_at)}` : "Never fired"}
        </div>
      </div>
      <div className="flex items-center gap-2">
        <Input
          type="number"
          min={1}
          max={100}
          value={threshold}
          disabled={!canEdit}
          onChange={(event) => {
            const next = Number(event.target.value);
            setThreshold(Number.isFinite(next) ? Math.min(100, Math.max(1, Math.round(next))) : 1);
          }}
          className="h-8 w-20 text-xs"
        />
        <span className="text-[11px] text-neutral-600">%</span>
      </div>
      <div className="flex items-center gap-2">
        <Switch
          checked={enabled}
          disabled={!canEdit}
          onCheckedChange={setEnabled}
          aria-label={`Enable ${metricLabels[metric]} alerts`}
        />
        <span className="text-[10.5px] text-neutral-500">{enabled ? "Enabled" : "Disabled"}</span>
      </div>
      {canEdit ? (
        <div className="ml-auto flex items-center gap-1.5">
          <Button
            size="sm"
            variant="secondary"
            disabled={!dirty || save.isPending}
            onClick={() => save.mutate()}
          >
            {save.isPending ? "Saving…" : "Save"}
          </Button>
          {rule ? (
            <Button
              size="icon-sm"
              variant="ghost"
              aria-label={`Remove ${metricLabels[metric]} alert`}
              disabled={remove.isPending}
              onClick={() => remove.mutate()}
            >
              <Trash2 className="h-3.5 w-3.5" />
            </Button>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}

function AlertEventRow({
  uuid,
  event,
  canEdit,
}: {
  uuid: string;
  event: AlertEvent;
  canEdit: boolean;
}) {
  const queryClient = useQueryClient();
  const acknowledge = useMutation({
    mutationFn: () => insightsApi.acknowledge(uuid, event.id),
    onSuccess: () => {
      toast.success("Alert acknowledged");
      void queryClient.invalidateQueries({ queryKey: ["insights-alerts", uuid] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  return (
    <div className="flex flex-wrap items-center gap-3 px-4 py-2.5">
      <Badge variant={event.acknowledged_at ? "outline" : "warning"}>
        {metricLabels[event.metric] ?? event.metric}
      </Badge>
      <div className="min-w-0 flex-1">
        <div className="text-[11.5px] text-neutral-300">{event.message}</div>
        <div className="text-[10px] text-neutral-600">{formatRelative(event.created_at)}</div>
      </div>
      {event.acknowledged_at ? (
        <span className="text-[10px] text-emerald-400">Acknowledged</span>
      ) : canEdit ? (
        <Button
          size="sm"
          variant="secondary"
          disabled={acknowledge.isPending}
          onClick={() => acknowledge.mutate()}
        >
          Acknowledge
        </Button>
      ) : null}
    </div>
  );
}
