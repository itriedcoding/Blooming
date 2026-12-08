import { qs, request } from "@/lib/api";

export type InsightRange = "1h" | "6h" | "24h" | "7d";

export type AlertMetric = "cpu" | "memory" | "disk";

export interface MetricSample {
  cpu_percent: number;
  memory_bytes: number;
  disk_bytes: number;
  recorded_at: string;
}

export interface InsightsSummary {
  cpu_avg: number;
  cpu_peak: number;
  memory_peak_bytes: number;
  disk_peak_bytes: number;
  sample_count: number;
}

export interface InsightsData {
  samples: MetricSample[];
  summary: InsightsSummary;
  limits: { memory_mb: number; disk_mb: number; cpu_percent: number };
  status: string;
}

export interface HealthCheck {
  id: string;
  label: string;
  status: "pass" | "warn" | "fail";
  detail: string;
}

export interface HealthReport {
  score: number;
  checks: HealthCheck[];
  generated_at: string;
}

export interface AlertRule {
  id: string;
  server_id: string;
  metric: AlertMetric;
  threshold: number;
  enabled: boolean;
  last_triggered_at: string | null;
  created_at: string;
  updated_at: string;
}

export interface AlertEvent {
  id: number;
  metric: AlertMetric;
  value: number;
  threshold: number;
  message: string;
  acknowledged_at: string | null;
  created_at: string;
}

export interface AlertsData {
  rules: AlertRule[];
  events: AlertEvent[];
}

export const insightsApi = {
  history: (uuid: string, range: InsightRange) =>
    request<{ data: InsightsData }>(`/client/servers/${uuid}/insights${qs({ range })}`),
  health: (uuid: string) => request<{ data: HealthReport }>(`/client/servers/${uuid}/health`),
  alerts: (uuid: string) => request<{ data: AlertsData }>(`/client/servers/${uuid}/alerts`),
  saveAlert: (uuid: string, metric: AlertMetric, body: { threshold: number; enabled: boolean }) =>
    request<{ data: AlertRule }>(`/client/servers/${uuid}/alerts/${metric}`, {
      method: "PUT",
      body,
    }),
  deleteAlert: (uuid: string, metric: AlertMetric) =>
    request<void>(`/client/servers/${uuid}/alerts/${metric}`, { method: "DELETE" }),
  acknowledge: (uuid: string, id: number) =>
    request<{ data: { id: number } }>(
      `/client/servers/${uuid}/alerts/events/${id}/acknowledge`,
      { method: "POST" },
    ),
};
