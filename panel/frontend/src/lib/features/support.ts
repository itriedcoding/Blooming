import { qs, request } from "@/lib/api";
import type { ApiList } from "@/lib/types";

export type TicketStatus = "open" | "pending" | "resolved" | "closed";
export type TicketPriority = "low" | "normal" | "high" | "urgent";
export type TicketCategory = "general" | "technical" | "billing" | "abuse";
export type AnnouncementLevel = "info" | "warning" | "critical";

export interface Ticket {
  id: string;
  uuid: string;
  user_id: string;
  server_id: string | null;
  subject: string;
  category: TicketCategory | string;
  priority: TicketPriority | string;
  status: TicketStatus | string;
  assigned_to: string | null;
  created_at: string;
  updated_at: string;
  last_reply_at: string | null;
  reply_count: number;
  owner_username: string;
  owner_email: string;
  owner_first: string;
  owner_last: string;
  server_name: string | null;
  assigned_name: string | null;
}

export interface TicketReply {
  id: number;
  ticket_id: string;
  user_id: string | null;
  author_name: string;
  is_staff: boolean;
  body: string;
  created_at: string;
}

export interface TicketDetail {
  ticket: Ticket;
  replies: TicketReply[];
}

export interface Announcement {
  id: string;
  title: string;
  body: string;
  level: AnnouncementLevel | string;
  active: boolean;
  starts_at: string;
  ends_at: string | null;
  created_at: string;
  creator_name: string | null;
}

export interface PanelNotification {
  id: number;
  kind: string;
  title: string;
  body: string;
  link: string | null;
  read_at: string | null;
  created_at: string;
}

export type NotificationPage = ApiList<PanelNotification> & {
  meta: ApiList<PanelNotification>["meta"] & { unread: number };
};

export interface CannedResponse {
  id: string;
  title: string;
  body: string;
  created_at: string;
  updated_at: string;
}

export interface TicketInput {
  subject: string;
  category: TicketCategory;
  priority: TicketPriority;
  server_id?: string;
  body: string;
}

export interface AnnouncementInput {
  title: string;
  body: string;
  level: AnnouncementLevel;
  active: boolean;
  ends_at?: string | null;
  clear_ends_at?: boolean;
}

export const supportApi = {
  tickets: (params: { page?: number; per_page?: number; status?: string } = {}) =>
    request<ApiList<Ticket>>(`/client/tickets${qs(params)}`),
  ticket: (uuid: string) => request<{ data: TicketDetail }>(`/client/tickets/${uuid}`),
  createTicket: (body: TicketInput) =>
    request<{ data: Ticket }>("/client/tickets", { method: "POST", body }),
  reply: (uuid: string, body: string) =>
    request<{ data: TicketDetail }>(`/client/tickets/${uuid}/replies`, {
      method: "POST",
      body: { body },
    }),
  close: (uuid: string) =>
    request<{ data: Ticket }>(`/client/tickets/${uuid}/close`, { method: "POST" }),
  announcements: () => request<{ data: Announcement[] }>("/client/announcements"),
  dismissAnnouncement: (id: string) =>
    request<{ data: boolean }>(`/client/announcements/${id}/dismiss`, { method: "POST" }),
  notifications: (params: { page?: number; per_page?: number; unread?: number } = {}) =>
    request<NotificationPage>(`/client/notifications${qs(params)}`),
  readNotification: (id: number) =>
    request<{ data: boolean }>(`/client/notifications/${id}/read`, { method: "POST" }),
  readAllNotifications: () =>
    request<{ data: { updated: number } }>("/client/notifications/read-all", { method: "POST" }),
  deleteNotification: (id: number) =>
    request<void>(`/client/notifications/${id}`, { method: "DELETE" }),
};

export const adminSupportApi = {
  tickets: (
    params: {
      page?: number;
      per_page?: number;
      status?: string;
      priority?: string;
      search?: string;
    } = {},
  ) => request<ApiList<Ticket>>(`/admin/tickets${qs(params)}`),
  ticket: (uuid: string) => request<{ data: TicketDetail }>(`/admin/tickets/${uuid}`),
  reply: (uuid: string, body: string, status?: string) =>
    request<{ data: TicketDetail }>(`/admin/tickets/${uuid}/replies`, {
      method: "POST",
      body: { body, status },
    }),
  update: (
    uuid: string,
    body: { status?: string; priority?: string; assigned_to?: string },
  ) => request<{ data: Ticket }>(`/admin/tickets/${uuid}`, { method: "PATCH", body }),
  remove: (uuid: string) => request<void>(`/admin/tickets/${uuid}`, { method: "DELETE" }),
  announcements: (params: { page?: number; per_page?: number } = {}) =>
    request<ApiList<Announcement>>(`/admin/announcements${qs(params)}`),
  createAnnouncement: (body: AnnouncementInput) =>
    request<{ data: Announcement }>("/admin/announcements", { method: "POST", body }),
  updateAnnouncement: (id: string, body: Partial<AnnouncementInput>) =>
    request<{ data: Announcement }>(`/admin/announcements/${id}`, { method: "PATCH", body }),
  deleteAnnouncement: (id: string) =>
    request<void>(`/admin/announcements/${id}`, { method: "DELETE" }),
  cannedResponses: () =>
    request<{ data: CannedResponse[] }>("/admin/ticket-canned-responses"),
  createCannedResponse: (body: { title: string; body: string }) =>
    request<{ data: CannedResponse }>("/admin/ticket-canned-responses", {
      method: "POST",
      body,
    }),
  updateCannedResponse: (id: string, body: { title: string; body: string }) =>
    request<{ data: CannedResponse }>(`/admin/ticket-canned-responses/${id}`, {
      method: "PATCH",
      body,
    }),
  deleteCannedResponse: (id: string) =>
    request<void>(`/admin/ticket-canned-responses/${id}`, { method: "DELETE" }),
};

export const ticketStatusTone: Record<string, "info" | "warning" | "success" | "muted"> = {
  open: "info",
  pending: "warning",
  resolved: "success",
  closed: "muted",
};

export const ticketPriorityTone: Record<string, "muted" | "outline" | "warning" | "danger"> = {
  low: "muted",
  normal: "outline",
  high: "warning",
  urgent: "danger",
};
