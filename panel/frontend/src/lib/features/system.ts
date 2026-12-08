import { qs, request } from "@/lib/api";
import type { ApiList } from "@/lib/types";

export interface SystemJobCounts {
  pending: number;
  running: number;
  failed: number;
  completed: number;
  completed_24h: number;
}

export interface SystemNodeHealth {
  id: string;
  name: string;
  fqdn: string;
  maintenance: boolean;
  last_seen_at: string | null;
  daemon_version: string | null;
  reachable: boolean;
  probed: boolean;
  latency_ms: number | null;
  servers: number;
  online_servers: number;
}

export interface SystemStatus {
  version: string;
  panel_url: string;
  uptime_seconds: number;
  database: { ok: boolean; latency_ms: number };
  cache: { redis_connected: boolean; driver: string };
  jobs: SystemJobCounts;
  counts: { users: number; servers: number; nodes: number; active_sessions: number };
  maintenance_mode: boolean;
  nodes: SystemNodeHealth[];
}

export interface Job {
  id: number;
  kind: string;
  status: "pending" | "running" | "completed" | "failed" | string;
  attempts: number;
  error: string | null;
  available_at: string;
  created_at: string;
  updated_at: string;
}

export interface ResourcePlan {
  id: string;
  name: string;
  description: string;
  memory_mb: number;
  disk_mb: number;
  cpu_percent: number;
  server_limit: number;
  assigned: number;
  created_at: string;
  updated_at: string;
}

export interface PlanInput {
  name: string;
  description: string;
  memory_mb: number;
  disk_mb: number;
  cpu_percent: number;
  server_limit: number;
}

export const systemApi = {
  status: () => request<{ data: SystemStatus }>("/admin/system"),
  jobs: (params: { status?: string; page?: number; per_page?: number } = {}) =>
    request<ApiList<Job>>(`/admin/jobs${qs(params)}`),
  retryJob: (id: number) =>
    request<{ data: { retried: boolean } }>(`/admin/jobs/${id}/retry`, { method: "POST" }),
  purgeJobs: (status: "completed" | "failed") =>
    request<{ data: { removed: number } }>("/admin/jobs/purge", {
      method: "POST",
      body: { status },
    }),
  purgeAudit: (days: number) =>
    request<{ data: { removed: number } }>("/admin/audit/purge", {
      method: "POST",
      body: { days },
    }),
  revokeSessions: (userId: string) =>
    request<{ data: { revoked: number } }>(`/admin/users/${userId}/sessions/revoke`, {
      method: "POST",
    }),
  plans: () => request<{ data: ResourcePlan[] }>("/admin/plans"),
  createPlan: (body: PlanInput) =>
    request<{ data: ResourcePlan }>("/admin/plans", { method: "POST", body }),
  updatePlan: (id: string, body: PlanInput) =>
    request<{ data: ResourcePlan }>(`/admin/plans/${id}`, { method: "PATCH", body }),
  deletePlan: (id: string) => request<void>(`/admin/plans/${id}`, { method: "DELETE" }),
  applyPlan: (id: string, userId: string) =>
    request<{ data: { user_id: string; username: string; plan: string } }>(
      `/admin/plans/${id}/apply`,
      { method: "POST", body: { user_id: userId } },
    ),
};
