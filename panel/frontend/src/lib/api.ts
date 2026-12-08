import type * as T from "./types";

export class ApiError extends Error {
  code: string;
  status: number;

  constructor(detail: string, code = "RequestFailed", status = 0) {
    super(detail);
    this.name = "ApiError";
    this.code = code;
    this.status = status;
  }
}

type QueryValue = string | number | boolean | undefined | null;

function qs(params?: Record<string, QueryValue>): string {
  if (!params) return "";
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params)) {
    if (value !== undefined && value !== null && value !== "") {
      search.set(key, String(value));
    }
  }
  const encoded = search.toString();
  return encoded ? `?${encoded}` : "";
}

interface RequestOptions {
  method?: "GET" | "POST" | "PUT" | "PATCH" | "DELETE";
  body?: unknown;
  signal?: AbortSignal;
}

export async function request<R>(path: string, options: RequestOptions = {}): Promise<R> {
  const response = await fetch(`/api${path}`, {
    method: options.method ?? "GET",
    credentials: "include",
    signal: options.signal,
    headers: {
      Accept: "application/json",
      ...(options.body !== undefined ? { "Content-Type": "application/json" } : {}),
    },
    body: options.body !== undefined ? JSON.stringify(options.body) : undefined,
  });

  if (response.status === 204) {
    return undefined as R;
  }

  const text = await response.text();
  let payload: unknown = null;
  if (text) {
    try {
      payload = JSON.parse(text);
    } catch {
      payload = null;
    }
  }

  if (!response.ok) {
    const errors = (payload as { errors?: { detail?: string; code?: string }[] } | null)?.errors;
    // A 401 from the session probe or a failed sign-in is expected; only other
    // endpoints signal that an established session has expired.
    if (
      response.status === 401 &&
      path !== "/auth/me" &&
      !path.startsWith("/auth/login")
    ) {
      window.dispatchEvent(new Event("blooming:unauthorized"));
    }
    throw new ApiError(
      errors?.[0]?.detail ?? `Request failed with status ${response.status}`,
      errors?.[0]?.code ?? "RequestFailed",
      response.status,
    );
  }

  return payload as R;
}

function upload(
  serverUuid: string,
  directory: string,
  file: File,
  onProgress?: (loaded: number, total: number) => void,
): Promise<void> {
  return new Promise((resolve, reject) => {
    const url = `/api/client/servers/${serverUuid}/files/upload?path=${encodeURIComponent(
      directory,
    )}&name=${encodeURIComponent(file.name)}`;
    const xhr = new XMLHttpRequest();
    xhr.open("POST", url);
    xhr.withCredentials = true;
    xhr.setRequestHeader("Content-Type", "application/octet-stream");
    xhr.upload.onprogress = (event) => {
      if (event.lengthComputable) onProgress?.(event.loaded, event.total);
    };
    xhr.onload = () => {
      if (xhr.status >= 200 && xhr.status < 300) {
        resolve();
        return;
      }
      let detail = `Upload failed (${xhr.status})`;
      try {
        const parsed = JSON.parse(xhr.responseText) as { errors?: { detail?: string }[] };
        detail = parsed.errors?.[0]?.detail ?? detail;
      } catch {
        // keep the generic message
      }
      reject(new ApiError(detail, "UploadFailed", xhr.status));
    };
    xhr.onerror = () => reject(new ApiError("Upload failed: network error"));
    xhr.send(file);
  });
}

export interface SiteInfo {
  panel_name: string;
  allow_registration: boolean;
  maintenance_mode: boolean;
  maintenance_message: string | null;
  login_announcement: string | null;
  version: string;
}

export interface ServerExtrasEntry {
  tags: string[];
  favorite: boolean;
  suspension_reason: string | null;
}

export type ServerExtras = Record<string, ServerExtrasEntry>;

export interface InviteCode {
  id: string;
  code: string;
  max_uses: number | null;
  uses: number;
  expires_at: string | null;
  created_at: string;
  created_by: string | null;
  exhausted: boolean;
  expired: boolean;
}

export interface BulkLifecycleResult {
  results: { uuid: string; ok: boolean; error?: string }[];
  succeeded: number;
  failed: number;
}

export interface NodeMetricSample {
  recorded_at: string;
  servers_total: number;
  servers_running: number;
  cpu_percent: number;
  memory_bytes: number;
  disk_bytes: number;
}

export interface AdminUserServer {
  uuid: string;
  name: string;
  status: string;
  suspended: boolean;
  install_status: string;
  memory_mb: number;
  disk_mb: number;
  cpu_percent: number;
  node: string;
  egg: string;
  created_at: string;
}

export interface FileSearchResult {
  results: { name: string; path: string; directory: boolean; size: number }[];
  truncated: boolean;
}

export const api = {
  auth: {
    login: (body: { username: string; password: string }) =>
      request<{ data: T.LoginResult }>("/auth/login", { method: "POST", body }),
    register: (body: {
      username: string;
      email: string;
      password: string;
      name_first?: string;
      name_last?: string;
      invite_code?: string;
    }) => request<{ data: { user: T.User } }>("/auth/register", { method: "POST", body }),
    site: () => request<{ data: SiteInfo }>("/auth/site"),
    logout: () => request<{ data: boolean }>("/auth/logout", { method: "POST" }),
    me: () => request<{ data: T.AuthMe }>("/auth/me"),
    password: (body: { current_password: string; new_password: string }) =>
      request<{ data: boolean }>("/auth/password", { method: "POST", body }),
    sessions: () => request<{ data: T.SessionInfo[] }>("/auth/sessions"),
    revokeSession: (id: string) =>
      request<{ data: boolean }>(`/auth/sessions/${id}`, { method: "DELETE" }),
  },

  client: {
    servers: () => request<{ data: T.ServerSummary[] }>("/client/servers"),
    utilization: () => request<{ data: Record<string, T.Utilization> }>("/client/servers/utilization"),
    server: (uuid: string) => request<{ data: T.ServerDetail }>(`/client/servers/${uuid}`),
    utilizationOne: (uuid: string) =>
      request<{ data: T.Utilization }>(`/client/servers/${uuid}/utilization`),
    power: (uuid: string, action: "start" | "stop" | "restart" | "kill") =>
      request<{ data: { status: string } }>(`/client/servers/${uuid}/power`, {
        method: "POST",
        body: { action },
      }),
    command: (uuid: string, command: string) =>
      request<void>(`/client/servers/${uuid}/command`, { method: "POST", body: { command } }),
    activity: (uuid: string, params: { page?: number; per_page?: number }) =>
      request<T.ApiList<T.Activity>>(`/client/servers/${uuid}/activity${qs(params)}`),
    rename: (uuid: string, body: { name: string; description?: string }) =>
      request<{ data: { name: string; description: string } }>(`/client/servers/${uuid}/settings`, {
        method: "PATCH",
        body,
      }),
    subusers: (uuid: string) =>
      request<{ data: T.Subuser[] }>(`/client/servers/${uuid}/subusers`),
    addSubuser: (uuid: string, body: { email: string; permissions: string[] }) =>
      request<{ data: T.Subuser }>(`/client/servers/${uuid}/subusers`, { method: "POST", body }),
    updateSubuser: (uuid: string, id: string, permissions: string[]) =>
      request<{ data: T.Subuser }>(`/client/servers/${uuid}/subusers/${id}`, {
        method: "PATCH",
        body: { permissions },
      }),
    removeSubuser: (uuid: string, id: string) =>
      request<void>(`/client/servers/${uuid}/subusers/${id}`, { method: "DELETE" }),
    startup: (uuid: string) => request<{ data: T.StartupData }>(`/client/servers/${uuid}/startup`),
    updateStartup: (uuid: string, body: { environment: Record<string, string>; image?: string }) =>
      request<{ data: { startup: string; image: string }; meta: { node_sync: string } }>(
        `/client/servers/${uuid}/startup`,
        { method: "PUT", body },
      ),
    allocations: (uuid: string) =>
      request<{ data: T.AssignedAllocations }>(`/client/servers/${uuid}/allocations`),
    assignAllocation: (uuid: string, allocation_id: string) =>
      request<{ data: { id: string; ip: string; port: number } }>(
        `/client/servers/${uuid}/allocations`,
        { method: "POST", body: { allocation_id } },
      ),
    releaseAllocation: (uuid: string, allocationId: string) =>
      request<void>(`/client/servers/${uuid}/allocations/${allocationId}`, { method: "DELETE" }),
    sftp: (uuid: string) => request<{ data: T.SftpInfo }>(`/client/servers/${uuid}/sftp`),
    account: () => request<{ data: T.AccountInfo }>("/client/account"),
    updateAccount: (body: { name_first?: string; name_last?: string; email?: string }) =>
      request<{ data: { name_first: string; name_last: string; email: string } }>(
        "/client/account",
        { method: "PATCH", body },
      ),
    apiKeys: () => request<{ data: T.ApiKey[] }>("/client/api-keys"),
    createApiKey: (body: { name: string; expires_in_days?: number; allowed_ips?: string[] }) =>
      request<{ data: { key: T.ApiKey; token: string }; meta: { notice: string } }>(
        "/client/api-keys",
        { method: "POST", body },
      ),
    deleteApiKey: (id: string) => request<void>(`/client/api-keys/${id}`, { method: "DELETE" }),

    serverExtras: () => request<{ data: ServerExtras }>("/client/server-extras"),
    tags: (uuid: string) =>
      request<{ data: { tags: string[] } }>(`/client/servers/${uuid}/tags`),
    setTags: (uuid: string, tags: string[]) =>
      request<{ data: { tags: string[] } }>(`/client/servers/${uuid}/tags`, {
        method: "PUT",
        body: { tags },
      }),
    notes: (uuid: string) =>
      request<{ data: { notes: string; admin_notes: string | null } }>(
        `/client/servers/${uuid}/notes`,
      ),
    updateNotes: (uuid: string, notes: string) =>
      request<{ data: { notes: string } }>(`/client/servers/${uuid}/notes`, {
        method: "PATCH",
        body: { notes },
      }),
    favorite: (uuid: string) =>
      request<void>(`/client/servers/${uuid}/favorite`, { method: "POST" }),
    unfavorite: (uuid: string) =>
      request<void>(`/client/servers/${uuid}/favorite`, { method: "DELETE" }),
    accountExportUrl: () => "/api/client/account/export",
    deleteAccount: (password: string) =>
      request<{ data: { deleted: boolean } }>("/client/account/delete", {
        method: "POST",
        body: { password },
      }),
  },

  files: {
    list: (uuid: string, path: string) =>
      request<{ data: T.FileEntry[] }>(
        `/client/servers/${uuid}/files${qs({ path })}`,
      ),
    contents: (uuid: string, path: string) =>
      request<{ data: { path: string; content: string } }>(
        `/client/servers/${uuid}/files/contents${qs({ path })}`,
      ),
    write: (uuid: string, path: string, content: string) =>
      request<void>(`/client/servers/${uuid}/files/write`, {
        method: "POST",
        body: { path, content },
      }),
    mkdir: (uuid: string, path: string, name: string) =>
      request<void>(`/client/servers/${uuid}/files/mkdir`, {
        method: "POST",
        body: { path, name },
      }),
    rename: (uuid: string, from: string, to: string) =>
      request<void>(`/client/servers/${uuid}/files/rename`, {
        method: "POST",
        body: { from, to },
      }),
    remove: (uuid: string, files: string[]) =>
      request<void>(`/client/servers/${uuid}/files/delete`, {
        method: "POST",
        body: { files },
      }),
    chmod: (uuid: string, path: string, mode: string) =>
      request<void>(`/client/servers/${uuid}/files/chmod`, {
        method: "POST",
        body: { path, mode },
      }),
    compress: (uuid: string, files: string[], name: string) =>
      request<void>(`/client/servers/${uuid}/files/compress`, {
        method: "POST",
        body: { files, name },
      }),
    decompress: (uuid: string, path: string, destination = "/") =>
      request<void>(`/client/servers/${uuid}/files/decompress`, {
        method: "POST",
        body: { path, destination },
      }),
    upload,
    downloadUrl: (uuid: string, path: string) =>
      `/api/client/servers/${uuid}/files/download${qs({ path })}`,
    search: (uuid: string, query: string, path = "/") =>
      request<{ data: FileSearchResult }>(
        `/client/servers/${uuid}/files/search${qs({ q: query, path })}`,
      ),
  },

  backups: {
    list: (uuid: string) =>
      request<{ data: T.Backup[] }>(`/client/servers/${uuid}/backups`),
    create: (uuid: string, body: { name?: string; ignored_files?: string[] }) =>
      request<{ data: T.Backup }>(`/client/servers/${uuid}/backups`, { method: "POST", body }),
    remove: (uuid: string, id: string) =>
      request<void>(`/client/servers/${uuid}/backups/${id}`, { method: "DELETE" }),
    restore: (uuid: string, id: string) =>
      request<{ data: { status: string } }>(`/client/servers/${uuid}/backups/${id}/restore`, {
        method: "POST",
      }),
    downloadUrl: (uuid: string, id: string) =>
      `/api/client/servers/${uuid}/backups/${id}/download`,
  },

  schedules: {
    list: (uuid: string) => request<{ data: T.Schedule[] }>(`/client/servers/${uuid}/schedules`),
    create: (uuid: string, body: unknown) =>
      request<{ data: T.Schedule }>(`/client/servers/${uuid}/schedules`, { method: "POST", body }),
    detail: (uuid: string, id: string) =>
      request<{ data: T.Schedule }>(`/client/servers/${uuid}/schedules/${id}`),
    update: (uuid: string, id: string, body: unknown) =>
      request<{ data: T.Schedule }>(`/client/servers/${uuid}/schedules/${id}`, {
        method: "PATCH",
        body,
      }),
    remove: (uuid: string, id: string) =>
      request<void>(`/client/servers/${uuid}/schedules/${id}`, { method: "DELETE" }),
    addTask: (uuid: string, id: string, body: unknown) =>
      request<{ data: T.ScheduleTask[] }>(`/client/servers/${uuid}/schedules/${id}/tasks`, {
        method: "POST",
        body,
      }),
    removeTask: (uuid: string, id: string, taskId: string) =>
      request<void>(`/client/servers/${uuid}/schedules/${id}/tasks/${taskId}`, {
        method: "DELETE",
      }),
    runNow: (uuid: string, id: string) =>
      request<{ data: { queued: boolean } }>(`/client/servers/${uuid}/schedules/${id}/run`, {
        method: "POST",
      }),
  },

  admin: {
    stats: () => request<{ data: T.AdminStats }>("/admin/stats"),
    audit: (params: { page?: number; per_page?: number; event?: string; actor?: string }) =>
      request<T.ApiList<T.AuditEntry>>(`/admin/audit${qs(params)}`),
    auditExportUrl: (params: { event?: string; actor?: string } = {}) =>
      `/api/admin/audit/export${qs(params)}`,
    users: (params: { page?: number; per_page?: number; search?: string } = {}) =>
      request<T.ApiList<T.User>>(`/admin/users${qs(params)}`),
    createUser: (body: unknown) => request<{ data: T.User }>("/admin/users", { method: "POST", body }),
    updateUser: (id: string, body: unknown) =>
      request<{ data: T.User }>(`/admin/users/${id}`, { method: "PATCH", body }),
    deleteUser: (id: string) => request<void>(`/admin/users/${id}`, { method: "DELETE" }),

    nodes: () => request<{ data: T.Node[] }>("/admin/nodes"),
    node: (id: string) => request<{ data: T.Node }>(`/admin/nodes/${id}`),
    createNode: (body: unknown) =>
      request<{ data: T.Node & { token: string; install: T.InstallDetails } }>("/admin/nodes", {
        method: "POST",
        body,
      }),
    updateNode: (id: string, body: unknown) =>
      request<{ data: T.Node }>(`/admin/nodes/${id}`, { method: "PATCH", body }),
    deleteNode: (id: string) => request<void>(`/admin/nodes/${id}`, { method: "DELETE" }),
    nodeSystem: (id: string) => request<{ data: T.NodeSystem }>(`/admin/nodes/${id}/system`),
    nodeInstall: (id: string) => request<{ data: T.InstallDetails }>(`/admin/nodes/${id}/install`),
    rotateToken: (id: string) =>
      request<{ data: T.InstallDetails }>(`/admin/nodes/${id}/token`, { method: "POST" }),
    allocations: (
      id: string,
      params: { page?: number; per_page?: number; search?: string; free?: boolean } = {},
    ) => request<T.ApiList<T.Allocation>>(`/admin/nodes/${id}/allocations${qs(params)}`),
    createAllocation: (id: string, body: { ip: string; port: number; alias?: string }) =>
      request<{ data: T.Allocation }>(`/admin/nodes/${id}/allocations`, { method: "POST", body }),
    bulkAllocations: (
      id: string,
      body: { ip: string; start_port: number; end_port: number; alias?: string },
    ) =>
      request<{ data: { created: number; skipped: number; range: { start: number; end: number } } }>(
        `/admin/nodes/${id}/allocations/bulk`,
        { method: "POST", body },
      ),
    deleteAllocation: (id: string, allocationId: string) =>
      request<void>(`/admin/nodes/${id}/allocations/${allocationId}`, { method: "DELETE" }),

    servers: (
      params: {
        page?: number;
        per_page?: number;
        search?: string;
        node_id?: string;
        owner_id?: string;
        status?: string;
      } = {},
    ) => request<T.ApiList<T.ServerSummary>>(`/admin/servers${qs(params)}`),
    server: (uuid: string) => request<{ data: T.ServerDetail }>(`/admin/servers/${uuid}`),
    createServer: (body: unknown) =>
      request<{ data: T.ServerSummary }>("/admin/servers", { method: "POST", body }),
    updateServer: (uuid: string, body: unknown) =>
      request<{ data: T.ServerSummary; meta: { node_sync: string } }>(`/admin/servers/${uuid}`, {
        method: "PATCH",
        body,
      }),
    deleteServer: (uuid: string) => request<void>(`/admin/servers/${uuid}`, { method: "DELETE" }),
    suspend: (uuid: string, reason?: string) =>
      request<{ data: { suspended: boolean; reason: string | null } }>(
        `/admin/servers/${uuid}/suspend`,
        { method: "POST", body: reason ? { reason } : {} },
      ),
    unsuspend: (uuid: string) =>
      request<{ data: { suspended: boolean } }>(`/admin/servers/${uuid}/unsuspend`, {
        method: "POST",
      }),
    bulkSuspend: (uuids: string[], reason?: string) =>
      request<{ data: BulkLifecycleResult }>("/admin/servers/bulk/suspend", {
        method: "POST",
        body: { uuids, reason },
      }),
    bulkUnsuspend: (uuids: string[]) =>
      request<{ data: BulkLifecycleResult }>("/admin/servers/bulk/unsuspend", {
        method: "POST",
        body: { uuids },
      }),
    bulkDelete: (uuids: string[]) =>
      request<{ data: BulkLifecycleResult }>("/admin/servers/bulk/delete", {
        method: "POST",
        body: { uuids },
      }),
    updateAdminNotes: (uuid: string, notes: string) =>
      request<{ data: { admin_notes: string } }>(`/admin/servers/${uuid}/notes`, {
        method: "PATCH",
        body: { notes },
      }),
    invites: () => request<T.ApiList<InviteCode>>("/admin/invites"),
    createInvite: (body: { code?: string; max_uses?: number; expires_in_days?: number }) =>
      request<{ data: InviteCode }>("/admin/invites", { method: "POST", body }),
    deleteInvite: (id: string) => request<void>(`/admin/invites/${id}`, { method: "DELETE" }),
    userServers: (id: string) =>
      request<T.ApiList<AdminUserServer>>(`/admin/users/${id}/servers`),
    impersonate: (id: string) =>
      request<{ data: { user: T.User; impersonated_by: string } }>(
        `/admin/users/${id}/impersonate`,
        { method: "POST" },
      ),
    nodeMetrics: (id: string, hours = 24) =>
      request<{ data: { hours: number; samples: NodeMetricSample[] } }>(
        `/admin/nodes/${id}/metrics${qs({ hours })}`,
      ),
    reinstall: (uuid: string) =>
      request<{ data: { install_status: string } }>(`/admin/servers/${uuid}/reinstall`, {
        method: "POST",
      }),
    cloneServer: (uuid: string, body: { name?: string }) =>
      request<{ data: T.ServerSummary }>(`/admin/servers/${uuid}/clone`, {
        method: "POST",
        body,
      }),
    transfer: (uuid: string, body: { node_id: string; allocation_id: string }) =>
      request<{ data: { transfer_status: string } }>(`/admin/servers/${uuid}/transfer`, {
        method: "POST",
        body,
      }),
    sync: (uuid: string) =>
      request<{ data: { synced: boolean } }>(`/admin/servers/${uuid}/sync`, { method: "POST" }),
    installLog: (uuid: string) =>
      request<{ data: { install_status: string; log: string } }>(
        `/admin/servers/${uuid}/install-log`,
      ),
    bulkPower: (action: "start" | "stop" | "restart" | "kill", uuids: string[]) =>
      request<{ data: T.BulkPowerResult }>("/admin/servers/bulk/power", {
        method: "POST",
        body: { action, uuids },
      }),

    updateStatus: () => request<{ data: T.UpdateStatus }>("/admin/update"),
    requestUpdate: (action: "check" | "install") =>
      request<{ data: { queued: string; message: string } }>("/admin/update", {
        method: "POST",
        body: { action },
      }),

    eggs: (params: { page?: number; per_page?: number; search?: string; category_id?: string } = {}) =>
      request<T.ApiList<T.EggSummary>>(`/admin/eggs${qs(params)}`),
    egg: (id: string) => request<{ data: T.EggDetail }>(`/admin/eggs/${id}`),
    updateEgg: (id: string, body: unknown) =>
      request<{ data: { id: string; name: string; warnings: string[] } }>(`/admin/eggs/${id}`, {
        method: "PATCH",
        body,
      }),
    deleteEgg: (id: string) => request<void>(`/admin/eggs/${id}`, { method: "DELETE" }),
    importEgg: (body: unknown) =>
      request<{ data: T.ImportResult }>("/admin/eggs/import", { method: "POST", body }),
    importEggUrl: (body: unknown) =>
      request<{ data: T.ImportResult }>("/admin/eggs/import/url", { method: "POST", body }),
    exportUrl: (id: string) => `/api/admin/eggs/${id}/export`,
    categories: () => request<{ data: T.EggCategory[] }>("/admin/egg-categories"),
    createCategory: (body: { name: string; description?: string }) =>
      request<{ data: T.EggCategory }>("/admin/egg-categories", { method: "POST", body }),
    updateCategory: (id: string, body: { name: string; description?: string }) =>
      request<{ data: T.EggCategory }>(`/admin/egg-categories/${id}`, { method: "PATCH", body }),
    deleteCategory: (id: string) =>
      request<void>(`/admin/egg-categories/${id}`, { method: "DELETE" }),
    collections: () => request<{ data: T.EggCollection[] }>("/admin/egg-collections"),
    createCollection: (body: { name: string; description?: string; source_url?: string }) =>
      request<{ data: T.EggCollection }>("/admin/egg-collections", { method: "POST", body }),
    deleteCollection: (id: string) =>
      request<void>(`/admin/egg-collections/${id}`, { method: "DELETE" }),

    settings: () => request<{ data: T.SettingsData }>("/admin/settings"),
    updateSettings: (settings: Record<string, unknown>) =>
      request<{ data: T.SettingsData }>("/admin/settings", { method: "PATCH", body: { settings } }),
  },
};

export { qs };
