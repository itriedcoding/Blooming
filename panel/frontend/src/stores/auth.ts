import { create } from "zustand";
import type { AuthMe, User } from "@/lib/types";

interface AuthState {
  user: User | null;
  permissions: { admin: boolean; root_admin: boolean };
  panel: { name: string; maintenance: boolean; version?: string };
  setSession: (me: AuthMe) => void;
  setUser: (user: User) => void;
  clear: () => void;
}

export const useAuthStore = create<AuthState>((set) => ({
  user: null,
  permissions: { admin: false, root_admin: false },
  panel: { name: "Blooming", maintenance: false, version: "1.0.0" },
  setSession: (me) =>
    set({
      user: me.user,
      permissions: me.permissions,
      panel: me.panel,
    }),
  setUser: (user) => set({ user }),
  clear: () =>
    set({
      user: null,
      permissions: { admin: false, root_admin: false },
      panel: { name: "Blooming", maintenance: false, version: "1.0.0" },
    }),
}));

interface UiState {
  sidebarOpen: boolean;
  setSidebarOpen: (open: boolean) => void;
}

export const useUiStore = create<UiState>((set) => ({
  sidebarOpen: false,
  setSidebarOpen: (open) => set({ sidebarOpen: open }),
}));
