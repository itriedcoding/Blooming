import { request } from "@/lib/api";

export interface CommandHistoryEntry {
  id: number;
  command: string;
  username: string | null;
  created_at: string;
}

export interface CommandSnippet {
  id: string;
  name: string;
  command: string;
  created_by_name: string | null;
  created_at: string;
  updated_at: string;
}

export interface StartupPreset {
  id: string;
  name: string;
  environment: Record<string, string>;
  image: string;
  created_at: string;
  updated_at: string;
}

export interface BackupPolicy {
  backup_keep_count: number;
  backup_keep_days: number;
  updated_at: string;
}

export type WebhookEvent = "power" | "backup" | "install" | "alert";

export interface Webhook {
  id: string;
  url: string;
  events: WebhookEvent[];
  enabled: boolean;
  has_secret: boolean;
  last_status: number | null;
  last_error: string;
  last_delivered_at: string | null;
  created_at: string;
  secret?: string;
}

export interface WebhookInput {
  url: string;
  events: WebhookEvent[];
  enabled?: boolean;
  secret?: string;
}

export interface WebhookTestResult {
  ok: boolean;
  status: number | null;
  error: string;
}

export interface WebhookDelivery {
  id: number;
  event: string;
  status: number | null;
  error: string;
  duration_ms: number;
  delivered_at: string;
}

export interface ScheduleRun {
  id: number;
  status: "success" | "failed";
  error: string;
  tasks_run: number;
  started_at: string;
  finished_at: string | null;
}

export const WEBHOOK_EVENTS: WebhookEvent[] = ["power", "backup", "install", "alert"];

export const automationApi = {
  history: (uuid: string) =>
    request<{ data: CommandHistoryEntry[] }>(`/client/servers/${uuid}/command-history`),
  clearHistory: (uuid: string) =>
    request<{ data: { removed: number } }>(`/client/servers/${uuid}/command-history`, {
      method: "DELETE",
    }),

  snippets: (uuid: string) =>
    request<{ data: CommandSnippet[] }>(`/client/servers/${uuid}/snippets`),
  createSnippet: (uuid: string, body: { name: string; command: string }) =>
    request<{ data: CommandSnippet }>(`/client/servers/${uuid}/snippets`, {
      method: "POST",
      body,
    }),
  updateSnippet: (uuid: string, id: string, body: { name: string; command: string }) =>
    request<{ data: CommandSnippet }>(`/client/servers/${uuid}/snippets/${id}`, {
      method: "PATCH",
      body,
    }),
  deleteSnippet: (uuid: string, id: string) =>
    request<void>(`/client/servers/${uuid}/snippets/${id}`, { method: "DELETE" }),

  presets: (uuid: string) =>
    request<{ data: StartupPreset[] }>(`/client/servers/${uuid}/startup-presets`),
  createPreset: (
    uuid: string,
    body: { name: string; environment: Record<string, string>; image?: string },
  ) =>
    request<{ data: StartupPreset }>(`/client/servers/${uuid}/startup-presets`, {
      method: "POST",
      body,
    }),
  deletePreset: (uuid: string, id: string) =>
    request<void>(`/client/servers/${uuid}/startup-presets/${id}`, { method: "DELETE" }),
  applyPreset: (uuid: string, id: string) =>
    request<{ data: { startup: string; image: string }; meta: { node_sync: string } }>(
      `/client/servers/${uuid}/startup-presets/${id}/apply`,
      { method: "POST" },
    ),

  policy: (uuid: string) => request<{ data: BackupPolicy }>(`/client/servers/${uuid}/policy`),
  updatePolicy: (uuid: string, body: { backup_keep_count: number; backup_keep_days: number }) =>
    request<{ data: BackupPolicy }>(`/client/servers/${uuid}/policy`, {
      method: "PUT",
      body,
    }),
  prune: (uuid: string) =>
    request<{ data: { removed: number; kept: number } }>(
      `/client/servers/${uuid}/policy/prune`,
      { method: "POST" },
    ),

  webhooks: (uuid: string) =>
    request<{ data: Webhook[] }>(`/client/servers/${uuid}/webhooks`),
  createWebhook: (uuid: string, body: WebhookInput) =>
    request<{ data: Webhook }>(`/client/servers/${uuid}/webhooks`, { method: "POST", body }),
  updateWebhook: (uuid: string, id: string, body: WebhookInput) =>
    request<{ data: Webhook }>(`/client/servers/${uuid}/webhooks/${id}`, {
      method: "PATCH",
      body,
    }),
  deleteWebhook: (uuid: string, id: string) =>
    request<void>(`/client/servers/${uuid}/webhooks/${id}`, { method: "DELETE" }),
  testWebhook: (uuid: string, id: string) =>
    request<{ data: WebhookTestResult }>(`/client/servers/${uuid}/webhooks/${id}/test`, {
      method: "POST",
    }),
  webhookDeliveries: (uuid: string, id: string) =>
    request<{ data: WebhookDelivery[] }>(`/client/servers/${uuid}/webhooks/${id}/deliveries`),
  redeliverWebhook: (uuid: string, id: string, deliveryId: number) =>
    request<{ data: WebhookTestResult }>(
      `/client/servers/${uuid}/webhooks/${id}/deliveries/${deliveryId}/redeliver`,
      { method: "POST" },
    ),

  scheduleRuns: (uuid: string, scheduleId: string) =>
    request<{ data: ScheduleRun[] }>(`/client/servers/${uuid}/schedules/${scheduleId}/runs`),
};
