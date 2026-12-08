import { create } from "zustand";
import { persist } from "zustand/middleware";
import {
  DEFAULT_ACCENT,
  DEFAULT_THEME,
  findThemePreset,
  normaliseAccent,
} from "@/lib/themes";

interface ThemeState {
  preset: string;
  accent: string;
  setPreset: (preset: string) => void;
  setAccent: (accent: string) => void;
  reset: () => void;
}

export const useThemeStore = create<ThemeState>()(
  persist(
    (set) => ({
      preset: DEFAULT_THEME.id,
      accent: DEFAULT_ACCENT,
      setPreset: (preset) => {
        const theme = findThemePreset(preset);
        set({ preset: theme.id, accent: theme.accent });
      },
      setAccent: (accent) => set({ accent: normaliseAccent(accent) }),
      reset: () => set({ preset: DEFAULT_THEME.id, accent: DEFAULT_ACCENT }),
    }),
    {
      name: "blooming-theme",
      partialize: (state) => ({ preset: state.preset, accent: state.accent }),
      merge: (persisted, current) => {
        const saved = persisted as Partial<ThemeState> | undefined;
        return {
          ...current,
          preset: findThemePreset(saved?.preset ?? "").id,
          accent: normaliseAccent(saved?.accent ?? DEFAULT_ACCENT),
        };
      },
    },
  ),
);
