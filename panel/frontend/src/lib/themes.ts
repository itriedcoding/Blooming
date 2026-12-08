export interface ThemePreset {
  id: string;
  name: string;
  description: string;
  hue: number;
  saturation: number;
  surface: number;
  accent: string;
}

export const THEME_PRESETS: ThemePreset[] = [
  {
    id: "obsidian",
    name: "Obsidian",
    description: "The original near-black control plane.",
    hue: 240,
    saturation: 5,
    surface: 3.2,
    accent: "#f4f4f5",
  },
  {
    id: "slate",
    name: "Slate",
    description: "Cool gray with an icy blue accent.",
    hue: 215,
    saturation: 18,
    surface: 6,
    accent: "#7dd3fc",
  },
  {
    id: "forest",
    name: "Forest",
    description: "Deep green surfaces and fresh mint.",
    hue: 155,
    saturation: 15,
    surface: 4.5,
    accent: "#86efac",
  },
  {
    id: "violet",
    name: "Violet",
    description: "Muted purple with a soft lavender accent.",
    hue: 270,
    saturation: 16,
    surface: 4.5,
    accent: "#c4b5fd",
  },
  {
    id: "ember",
    name: "Ember",
    description: "Warm charcoal with an amber accent.",
    hue: 25,
    saturation: 17,
    surface: 4.5,
    accent: "#fdba74",
  },
  {
    id: "ocean",
    name: "Ocean",
    description: "Blue-black surfaces with bright cyan.",
    hue: 200,
    saturation: 28,
    surface: 4.5,
    accent: "#67e8f9",
  },
];

export const ACCENT_SWATCHES = [
  { name: "Chalk", value: "#f4f4f5" },
  { name: "Sky", value: "#7dd3fc" },
  { name: "Mint", value: "#86efac" },
  { name: "Lavender", value: "#c4b5fd" },
  { name: "Amber", value: "#fdba74" },
  { name: "Rose", value: "#fda4af" },
];

export const DEFAULT_THEME = THEME_PRESETS[0];
export const DEFAULT_ACCENT = DEFAULT_THEME.accent;

const NEUTRAL_STOPS: [number, number][] = [
  [50, 97],
  [100, 93],
  [200, 86],
  [300, 75],
  [400, 64],
  [500, 50],
  [600, 39],
  [700, 30],
  [800, 21],
  [900, 13],
  [950, 7],
];

export function findThemePreset(id: string): ThemePreset {
  return THEME_PRESETS.find((preset) => preset.id === id) ?? DEFAULT_THEME;
}

export function normaliseAccent(value: string): string {
  return /^#[0-9a-f]{6}$/i.test(value) ? value.toLowerCase() : DEFAULT_ACCENT;
}

function hexToHsl(hex: string): { h: number; s: number; l: number } {
  const value = normaliseAccent(hex).slice(1);
  const r = parseInt(value.slice(0, 2), 16) / 255;
  const g = parseInt(value.slice(2, 4), 16) / 255;
  const b = parseInt(value.slice(4, 6), 16) / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const delta = max - min;
  let hue = 0;

  if (delta !== 0) {
    if (max === r) hue = ((g - b) / delta) % 6;
    else if (max === g) hue = (b - r) / delta + 2;
    else hue = (r - g) / delta + 4;
    hue *= 60;
    if (hue < 0) hue += 360;
  }

  const lightness = (max + min) / 2;
  const saturation = delta === 0 ? 0 : delta / (1 - Math.abs(2 * lightness - 1));
  return {
    h: Math.round(hue),
    s: Math.round(saturation * 100),
    l: Math.round(lightness * 100),
  };
}

function accentTokens(hex: string): { primary: string; foreground: string } {
  const { h, s, l } = hexToHsl(hex);
  return {
    primary: `${h} ${s}% ${l}%`,
    foreground: l > 58 ? "240 6% 8%" : "0 0% 98%",
  };
}

export function presetPreview(preset: ThemePreset): {
  background: string;
  card: string;
  border: string;
  text: string;
} {
  return {
    background: `hsl(${preset.hue} ${preset.saturation}% ${preset.surface}%)`,
    card: `hsl(${preset.hue} ${preset.saturation}% ${preset.surface + 1.5}%)`,
    border: `hsl(${preset.hue} ${preset.saturation}% ${preset.surface + 14}%)`,
    text: `hsl(${preset.hue} ${Math.max(preset.saturation * 0.4, 2)}% 96%)`,
  };
}

/**
 * Applies a preset to the CSS variables consumed by Tailwind. Neutral stops are
 * generated from the surface hue so every existing `neutral-*` utility follows
 * the theme without component-specific overrides.
 */
export function applyTheme(presetId: string, accent: string): void {
  const preset = findThemePreset(presetId);
  const root = document.documentElement;
  const accentColor = normaliseAccent(accent);
  const primary = accentTokens(accentColor);

  for (const [stop, lightness] of NEUTRAL_STOPS) {
    root.style.setProperty(`--neutral-${stop}`, `${preset.hue} ${preset.saturation}% ${lightness}%`);
  }

  root.style.setProperty(
    "--background",
    `${preset.hue} ${preset.saturation}% ${preset.surface}%`,
  );
  root.style.setProperty(
    "--card",
    `${preset.hue} ${preset.saturation}% ${preset.surface + 1.3}%`,
  );
  root.style.setProperty(
    "--popover",
    `${preset.hue} ${preset.saturation}% ${preset.surface + 2.5}%`,
  );
  root.style.setProperty(
    "--sidebar",
    `${preset.hue} ${preset.saturation}% ${Math.max(preset.surface - 0.8, 1.5)}%`,
  );
  root.style.setProperty("--foreground", `${preset.hue} 4% 96%`);
  root.style.setProperty("--card-foreground", `${preset.hue} 4% 96%`);
  root.style.setProperty("--muted", `${preset.hue} ${preset.saturation}% 10%`);
  root.style.setProperty("--muted-foreground", `${preset.hue} 5% 60%`);
  root.style.setProperty("--accent", `${preset.hue} ${preset.saturation}% 16%`);
  root.style.setProperty("--accent-foreground", "0 0% 98%");
  root.style.setProperty("--border", `${preset.hue} ${preset.saturation}% 17%`);
  root.style.setProperty("--input", `${preset.hue} ${preset.saturation}% 21%`);
  root.style.setProperty("--primary", primary.primary);
  root.style.setProperty("--primary-foreground", primary.foreground);
  root.style.setProperty("--ring", primary.primary);
  root.dataset.theme = preset.id;
  document
    .querySelector('meta[name="theme-color"]')
    ?.setAttribute("content", `hsl(${preset.hue} ${preset.saturation}% ${preset.surface}%)`);
}

