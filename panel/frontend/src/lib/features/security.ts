import type { ApiList, LoginResult } from "@/lib/types";
import { qs, request } from "@/lib/api";

export interface TwoFactorStatus {
  enabled: boolean;
  confirmed_at: string | null;
  recovery_codes_remaining: number;
}

export interface TwoFactorSetup {
  secret: string;
  otpauth_uri: string;
  recovery_codes: string[];
}

export interface ActivityEntry {
  kind: "account" | "server";
  event: string;
  detail: string;
  ip: string;
  created_at: string;
  server_name: string | null;
}

export type NotificationPreferenceKey =
  | "ticket_reply"
  | "alert"
  | "announcement"
  | "backup"
  | "install"
  | "login";

export type NotificationPreferences = Record<NotificationPreferenceKey, boolean>;

export const NOTIFICATION_PREFERENCE_LABELS: Record<NotificationPreferenceKey, string> = {
  ticket_reply: "Support ticket replies",
  alert: "Server resource alerts",
  announcement: "Panel announcements",
  backup: "Backup completion",
  install: "Server installation finished",
  login: "New sign-ins to your account",
};

export const securityApi = {
  login: (body: { username: string; password: string; totp?: string }) =>
    request<{ data: LoginResult }>("/auth/login", { method: "POST", body }),

  twoFactor: () => request<{ data: TwoFactorStatus }>("/client/account/2fa"),
  startTwoFactor: () =>
    request<{ data: TwoFactorSetup }>("/client/account/2fa/start", { method: "POST", body: {} }),
  confirmTwoFactor: (code: string) =>
    request<{ data: { enabled: boolean } }>("/client/account/2fa/confirm", {
      method: "POST",
      body: { code },
    }),
  disableTwoFactor: (password: string) =>
    request<{ data: { enabled: boolean } }>("/client/account/2fa/disable", {
      method: "POST",
      body: { password },
    }),
  regenerateRecoveryCodes: (body: { code?: string; password?: string }) =>
    request<{ data: { recovery_codes: string[] } }>("/client/account/2fa/recovery-codes", {
      method: "POST",
      body,
    }),

  activity: (params: { page?: number; per_page?: number; kind?: string } = {}) =>
    request<ApiList<ActivityEntry>>(`/client/account/activity${qs(params)}`),

  preferences: () =>
    request<{ data: NotificationPreferences }>("/client/notification-preferences"),
  updatePreferences: (body: Partial<NotificationPreferences>) =>
    request<{ data: NotificationPreferences }>("/client/notification-preferences", {
      method: "PUT",
      body,
    }),
};
