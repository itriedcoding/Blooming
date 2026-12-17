import { request } from "@/lib/api";

export interface StartupSnapshot {
  version: 1;
  exported_at: string;
  server: { name: string; uuid_short: string };
  egg: { name: string };
  startup: string;
  image: string;
  environment: Record<string, string>;
}

export interface SnapshotImportResult {
  startup: string;
  image: string;
  changed: string[];
}

export const snapshotApi = {
  export: (uuid: string) =>
    request<{ data: StartupSnapshot }>(`/client/servers/${uuid}/startup/snapshot`),
  import: (uuid: string, snapshot: Partial<StartupSnapshot>) =>
    request<{ data: SnapshotImportResult; meta: { node_sync: string } }>(
      `/client/servers/${uuid}/startup/snapshot`,
      { method: "PUT", body: snapshot },
    ),
};
