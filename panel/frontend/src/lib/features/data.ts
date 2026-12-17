import { request } from "@/lib/api";
import type { Backup } from "@/lib/types";

export interface LockableBackup extends Backup {
  locked: boolean;
}

export const dataApi = {
  setBackupLock: (uuid: string, backup: string, locked: boolean) =>
    request<{ data: LockableBackup }>(`/client/servers/${uuid}/backups/${backup}`, {
      method: "PATCH",
      body: { locked },
    }),
  activityExportUrl: (uuid: string) => `/api/client/servers/${uuid}/activity/export`,
  metricsExportUrl: (uuid: string, hours: number) =>
    `/api/client/servers/${uuid}/insights/samples/export?hours=${hours}`,
};

export function downloadUrl(href: string) {
  const link = document.createElement("a");
  link.href = href;
  link.rel = "noreferrer";
  document.body.append(link);
  link.click();
  link.remove();
}
