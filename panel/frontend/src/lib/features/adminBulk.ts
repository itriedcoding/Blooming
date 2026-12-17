import { request } from "@/lib/api";

export type BulkServerAction = "suspend" | "unsuspend" | "delete";
export type BulkUserAction = "suspend" | "unsuspend" | "revoke_sessions" | "delete";

export interface BulkServerResultItem {
  uuid: string;
  name?: string;
  ok: boolean;
  error: string;
}

export interface BulkUserResultItem {
  id: string;
  username?: string;
  ok: boolean;
  error: string;
}

export interface BulkResult<Item> {
  action: string;
  results: Item[];
  succeeded: number;
  failed: number;
}

export function bulkServerAction(action: BulkServerAction, uuids: string[]) {
  return request<{ data: BulkResult<BulkServerResultItem> }>("/admin/servers/bulk", {
    method: "POST",
    body: { action, uuids },
  });
}

export function bulkUserAction(action: BulkUserAction, ids: string[]) {
  return request<{ data: BulkResult<BulkUserResultItem> }>("/admin/users/bulk", {
    method: "POST",
    body: { action, ids },
  });
}
