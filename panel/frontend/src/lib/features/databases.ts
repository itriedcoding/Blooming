import { request } from "@/lib/api";

export interface DatabaseHostRef {
  name: string;
  host: string;
  port: number;
}

export interface ServerDatabase {
  id: string;
  uuid: string;
  name: string;
  username: string;
  password: string | null;
  remote: string;
  created_at: string;
  host: DatabaseHostRef;
}

export interface AvailableDatabaseHost {
  id: string;
  name: string;
  host: string;
  port: number;
  max_databases: number;
  database_count: number;
  available: boolean;
  maintenance: boolean;
  node_name: string;
}

export interface DatabaseHost {
  id: string;
  name: string;
  host: string;
  port: number;
  username: string;
  has_password: boolean;
  max_databases: number;
  database_count: number;
  node_id: string | null;
  node_name: string;
  maintenance: boolean;
  created_at: string;
  updated_at: string;
}

export interface HostedDatabase {
  id: string;
  uuid: string;
  name: string;
  username: string;
  remote: string;
  created_at: string;
  server: { uuid: string; name: string };
  owner: string;
}

export interface HostConnectionTest {
  reachable: boolean;
  latency_ms: number;
  address: string;
  error: string;
}

export interface DatabaseHostInput {
  name: string;
  host: string;
  port: number;
  username: string;
  password?: string;
  clear_password?: boolean;
  max_databases: number;
  node_id: string;
  maintenance?: boolean;
}

export const databasesApi = {
  list: (uuid: string) =>
    request<{ data: ServerDatabase[] }>(`/client/servers/${uuid}/databases`),
  create: (uuid: string, body: { host_id: string; name?: string; remote?: string }) =>
    request<{ data: ServerDatabase }>(`/client/servers/${uuid}/databases`, {
      method: "POST",
      body,
    }),
  rotatePassword: (uuid: string, id: string) =>
    request<{ data: { password: string } }>(
      `/client/servers/${uuid}/databases/${id}/password`,
      { method: "POST" },
    ),
  remove: (uuid: string, id: string) =>
    request<void>(`/client/servers/${uuid}/databases/${id}`, { method: "DELETE" }),
  hosts: (uuid: string) =>
    request<{ data: { hosts: AvailableDatabaseHost[]; server_databases: number } }>(
      `/client/servers/${uuid}/database-hosts`,
    ),
};

export const adminDatabasesApi = {
  hosts: () => request<{ data: DatabaseHost[] }>("/admin/database-hosts"),
  createHost: (body: DatabaseHostInput) =>
    request<{ data: DatabaseHost }>("/admin/database-hosts", { method: "POST", body }),
  updateHost: (id: string, body: Partial<DatabaseHostInput>) =>
    request<{ data: DatabaseHost }>(`/admin/database-hosts/${id}`, {
      method: "PATCH",
      body,
    }),
  deleteHost: (id: string) =>
    request<void>(`/admin/database-hosts/${id}`, { method: "DELETE" }),
  testHost: (id: string) =>
    request<{ data: HostConnectionTest }>(`/admin/database-hosts/${id}/test`, {
      method: "POST",
    }),
  hostDatabases: (id: string) =>
    request<{ data: HostedDatabase[] }>(`/admin/database-hosts/${id}/databases`),
};
