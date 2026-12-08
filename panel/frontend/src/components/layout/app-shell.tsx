import { useEffect, useState } from "react";
import { Link, NavLink, Outlet, useLocation, useNavigate } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  BookOpen,
  CheckCircle2,
  ChevronsUpDown,
  Cpu,
  Database,
  Download,
  ExternalLink,
  Gauge,
  Keyboard,
  KeyRound,
  Layers,
  LayoutDashboard,
  LifeBuoy,
  LogOut,
  Megaphone,
  Menu,
  Network,
  Package,
  ScrollText,
  Search,
  Server,
  Settings,
  ShieldCheck,
  RefreshCw,
  ShieldAlert,
  Ticket,
  TriangleAlert,
  UserRound,
  Users,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { cn, initials } from "@/lib/utils";
import { useAuthStore, useUiStore } from "@/stores/auth";
import { CommandPalette } from "@/components/layout/command-palette";
import { AnnouncementBanner, NotificationBell } from "@/components/notification-bell";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

export function Logo({ compact = false }: { compact?: boolean }) {
  return (
    <Link to="/" className="flex items-center gap-2.5">
      <span className="flex h-7 w-7 items-center justify-center rounded border border-neutral-700 bg-neutral-900">
        <svg viewBox="0 0 16 16" className="h-3.5 w-3.5" aria-hidden="true">
          <path d="M3 3h7.1c2.5 0 4.1 1.2 4.1 3.3 0 1.3-.7 2.2-1.8 2.7 1.5.4 2.4 1.5 2.4 3 0 2.4-1.7 3.8-4.5 3.8H3V3Zm2.4 2.1v3h3.9c1.2 0 1.8-.5 1.8-1.5s-.6-1.5-1.8-1.5H5.4Zm0 5v3.3h4.2c1.3 0 2-.6 2-1.6s-.7-1.7-2-1.7H5.4Z" fill="currentColor" />
        </svg>
      </span>
      {compact ? null : (
        <span className="flex flex-col leading-none">
          <span className="text-[13px] font-semibold tracking-tight text-neutral-100">Blooming</span>
          <span className="mt-0.5 text-[9px] uppercase tracking-[0.22em] text-neutral-600">Panel</span>
        </span>
      )}
    </Link>
  );
}

const primaryNav = [
  { to: "/", label: "Overview", icon: LayoutDashboard, end: true },
  { to: "/support", label: "Support", icon: LifeBuoy, end: false },
  { to: "/account", label: "Account", icon: UserRound, end: false },
  { to: "/account/security", label: "Security", icon: ShieldCheck, end: false },
];

const adminNav = [
  { to: "/admin", label: "Admin overview", icon: Gauge, end: true },
  { to: "/admin/servers", label: "Servers", icon: Server, end: false },
  { to: "/admin/nodes", label: "Nodes", icon: Network, end: false },
  { to: "/admin/eggs", label: "Egg library", icon: Package, end: false },
  { to: "/admin/database-hosts", label: "Database hosts", icon: Database, end: false },
  { to: "/admin/plans", label: "Plans", icon: Layers, end: false },
  { to: "/admin/users", label: "Users", icon: Users, end: false },
  { to: "/admin/invites", label: "Invite codes", icon: KeyRound, end: false },
  { to: "/admin/support", label: "Support queue", icon: Ticket, end: false },
  { to: "/admin/announcements", label: "Announcements", icon: Megaphone, end: false },
  { to: "/admin/system", label: "System", icon: Cpu, end: false },
  { to: "/admin/audit", label: "Audit log", icon: ScrollText, end: false },
  { to: "/admin/settings", label: "Settings", icon: Settings, end: false },
];

function NavItem({
  to,
  label,
  icon: Icon,
  end,
}: {
  to: string;
  label: string;
  icon: typeof LayoutDashboard;
  end?: boolean;
}) {
  return (
    <NavLink
      to={to}
      end={end}
      onClick={() => useUiStore.getState().setSidebarOpen(false)}
      className={({ isActive }) =>
        cn(
          "group flex items-center gap-2.5 rounded px-2.5 py-[7px] text-[12.5px] transition-colors",
          isActive
            ? "bg-neutral-900 text-neutral-100"
            : "text-neutral-500 hover:bg-neutral-900/50 hover:text-neutral-200",
        )
      }
    >
      <Icon className="h-3.5 w-3.5 shrink-0" />
      <span className="truncate">{label}</span>
    </NavLink>
  );
}

function UpdateCard() {
  const queryClient = useQueryClient();
  const permissions = useAuthStore((state) => state.permissions);
  const panel = useAuthStore((state) => state.panel);
  const version = panel.version ?? "1.0.3";

  const update = useQuery({
    queryKey: ["admin-update"],
    queryFn: async () => (await api.admin.updateStatus()).data,
    enabled: permissions.admin,
    refetchInterval: (query) => {
      const state = query.state.data?.state;
      return state === "checking" || state === "downloading" || state === "installing"
        ? 4000
        : 60000;
    },
  });

  const request = useMutation({
    mutationFn: (action: "check" | "install") => api.admin.requestUpdate(action),
    onSuccess: (result) => {
      toast.success(result.data.message);
      void update.refetch();
      void queryClient.invalidateQueries({ queryKey: ["admin-audit"] });
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Unable to queue the update"),
  });

  if (!permissions.admin) return null;

  const status = update.data;
  const busy =
    status?.state === "checking" || status?.state === "downloading" || status?.state === "installing";
  const available = Boolean(status?.available);
  const label = update.isLoading
    ? "Checking update status…"
    : update.error || !status
      ? "Update status unavailable"
      : !status.supported
        ? "Updater not installed"
        : status.state === "failed"
          ? "Last update failed"
          : status.state === "no_release"
            ? "No release published"
            : busy
              ? "Installing update…"
              : available
                ? `v${status.latest_version} available`
                : "Up to date";
  const tone =
    status?.state === "failed" || update.error
      ? "bg-red-400"
      : busy
        ? "bg-sky-400"
        : status?.state === "no_release"
          ? "bg-neutral-500"
          : available
            ? "bg-amber-400"
            : "bg-emerald-400";

  return (
    <div className="rounded border border-neutral-900 bg-neutral-950/40 px-2.5 py-2">
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-2">
          <span className={cn("h-1.5 w-1.5 shrink-0 rounded-full", tone)} />
          <span className="truncate text-[11px] text-neutral-300">Panel updates</span>
        </div>
        <span className="shrink-0 font-mono text-[9.5px] text-neutral-600">v{version}</span>
      </div>
      <div className="mt-1 truncate text-[10px] text-neutral-600" title={status?.message ?? label}>
        {label}
      </div>
      <div className="mt-2 flex items-center gap-1.5">
        <Button
          variant="secondary"
          size="sm"
          className="h-6 px-2 text-[10px]"
          disabled={busy || request.isPending || !permissions.root_admin || !status?.supported}
          title={permissions.root_admin ? "Check for a new release" : "Root administrator required"}
          onClick={() => request.mutate("check")}
        >
          <RefreshCw className={cn("h-3 w-3", busy && "animate-spin")} />
          Check
        </Button>
        {available ? (
          <Button
            size="sm"
            className="h-6 px-2 text-[10px]"
            disabled={!permissions.root_admin || busy || request.isPending}
            title={permissions.root_admin ? "Install the latest release" : "Root administrator required"}
            onClick={() => request.mutate("install")}
          >
            <Download className="h-3 w-3" />
            Install
          </Button>
        ) : null}
      </div>
      <a
        href={status?.release_url ?? "https://github.com/itriedcoding/Blooming/releases"}
        target="_blank"
        rel="noreferrer"
        className="mt-1.5 inline-flex items-center gap-1 text-[9.5px] text-neutral-600 transition-colors hover:text-neutral-300"
      >
        <ExternalLink className="h-2.5 w-2.5" />
        Release notes
      </a>
      {status?.state === "failed" && status.error ? (
        <div className="mt-1.5 flex items-start gap-1 text-[9.5px] leading-relaxed text-red-400">
          <TriangleAlert className="mt-0.5 h-2.5 w-2.5 shrink-0" />
          <span className="line-clamp-2">{status.error}</span>
        </div>
      ) : status?.state === "success" ? (
        <div className="mt-1.5 flex items-center gap-1 text-[9.5px] text-emerald-400">
          <CheckCircle2 className="h-2.5 w-2.5" /> Restarted on the new release
        </div>
      ) : null}
    </div>
  );
}

function Sidebar({ onSearch, onShortcuts }: { onSearch: () => void; onShortcuts: () => void }) {
  const location = useLocation();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const user = useAuthStore((state) => state.user);
  const permissions = useAuthStore((state) => state.permissions);
  const panel = useAuthStore((state) => state.panel);
  const clear = useAuthStore((state) => state.clear);

  const name = user ? `${user.name_first} ${user.name_last}`.trim() || user.username : "";

  const logout = async () => {
    try {
      await api.auth.logout();
    } catch {
      // the session may already be gone
    }
    clear();
    queryClient.clear();
    toast.success("Signed out");
    navigate("/login", { replace: true });
  };

  return (
    <div className="flex h-full flex-col">
      <div className="flex h-14 items-center justify-between border-b border-neutral-900 px-4">
        <Logo />
        <div className="flex items-center gap-1.5">
          <NotificationBell />
          <span className="rounded border border-neutral-800 px-1.5 py-0.5 text-[9px] uppercase tracking-[0.1em] text-neutral-600">
            {panel.maintenance ? "Maint." : `v${panel.version ?? "1.0.3"}`}
          </span>
        </div>
      </div>

      <nav className="flex-1 space-y-6 overflow-y-auto px-2.5 py-4">
        <button
          type="button"
          onClick={onSearch}
          className="flex w-full items-center gap-2 rounded border border-neutral-900 px-2.5 py-[7px] text-left text-[12px] text-neutral-600 transition-colors hover:border-neutral-800 hover:text-neutral-300"
        >
          <Search className="h-3.5 w-3.5 shrink-0" />
          <span className="flex-1">Search</span>
          <kbd className="rounded border border-neutral-800 px-1 py-0.5 font-mono text-[8.5px] text-neutral-700">
            Ctrl K
          </kbd>
        </button>
        <div className="space-y-0.5">
          {primaryNav.map((item) => (
            <NavItem key={item.to} {...item} />
          ))}
        </div>

        {permissions.admin ? (
          <div>
            <div className="mb-1.5 px-2.5 text-[9px] font-medium uppercase tracking-[0.16em] text-neutral-700">
              Administration
            </div>
            <div className="space-y-0.5">
              {adminNav.map((item) => (
                <NavItem key={item.to} {...item} />
              ))}
            </div>
          </div>
        ) : null}
      </nav>

      <div className="space-y-2 border-t border-neutral-900 p-2.5">
        <UpdateCard />

        <a
          href="/docs/"
          target="_blank"
          rel="noreferrer"
          className="flex items-center gap-2.5 rounded px-2.5 py-[7px] text-[12.5px] text-neutral-500 transition-colors hover:bg-neutral-900/50 hover:text-neutral-200"
        >
          <BookOpen className="h-3.5 w-3.5" />
          Documentation
        </a>

        <button
          type="button"
          onClick={onShortcuts}
          className="flex w-full items-center gap-2.5 rounded px-2.5 py-[7px] text-left text-[12.5px] text-neutral-500 transition-colors hover:bg-neutral-900/50 hover:text-neutral-200"
        >
          <Keyboard className="h-3.5 w-3.5" />
          Keyboard shortcuts
          <kbd className="ml-auto rounded border border-neutral-800 px-1 py-0.5 font-mono text-[8.5px] text-neutral-700">
            ?
          </kbd>
        </button>

        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <button className="flex w-full items-center gap-2.5 rounded border border-neutral-900 px-2 py-2 text-left transition-colors hover:border-neutral-800 hover:bg-neutral-900/40">
              <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-neutral-800 text-[10px] font-medium text-neutral-200">
                {initials(name || "F")}
              </span>
              <span className="min-w-0 flex-1">
                <span className="block truncate text-[12px] font-medium text-neutral-200">{name}</span>
                <span className="block truncate text-[10px] text-neutral-600">{user?.email}</span>
              </span>
              <ChevronsUpDown className="h-3 w-3 shrink-0 text-neutral-600" />
            </button>
          </DropdownMenuTrigger>
          <DropdownMenuContent align="start" side="top" className="w-[215px]">
            <DropdownMenuLabel>{permissions.root_admin ? "Root administrator" : permissions.admin ? "Administrator" : "Client account"}</DropdownMenuLabel>
            <DropdownMenuItem asChild>
              <Link to="/account">
                <UserRound /> Account settings
              </Link>
            </DropdownMenuItem>
            {permissions.admin ? (
              <DropdownMenuItem asChild>
                <Link to="/admin/settings">
                  <ShieldAlert /> Panel settings
                </Link>
              </DropdownMenuItem>
            ) : null}
            <DropdownMenuSeparator />
            <DropdownMenuItem onSelect={() => void logout()}>
              <LogOut /> Sign out
            </DropdownMenuItem>
          </DropdownMenuContent>
        </DropdownMenu>
      </div>
      <div className="px-4 pb-3 text-[9px] uppercase tracking-[0.14em] text-neutral-800">
        {location.pathname.startsWith("/admin") ? "Administration" : "Control plane"}
      </div>
    </div>
  );
}

const shortcutGroups: { title: string; items: { keys: string; action: string }[] }[] = [
  {
    title: "Everywhere",
    items: [
      { keys: "Ctrl K", action: "Open the command palette" },
      { keys: "?", action: "Show or hide this shortcut list" },
      { keys: "/", action: "Focus the page search (on pages that have one)" },
      { keys: "Esc", action: "Close dialogs and overlays" },
    ],
  },
  {
    title: "Go to",
    items: [
      { keys: "g then d", action: "Dashboard" },
      { keys: "g then a", action: "Account" },
      { keys: "g then s", action: "Admin servers (administrators)" },
      { keys: "g then u", action: "Admin users (administrators)" },
    ],
  },
];

function ShortcutsOverlay({ onClose }: { onClose: () => void }) {
  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4">
      <button
        aria-label="Close keyboard shortcuts"
        className="absolute inset-0 bg-black/70"
        onClick={onClose}
      />
      <div className="relative w-full max-w-md rounded-lg border border-neutral-800 bg-neutral-950 p-5 shadow-2xl">
        <div className="mb-4 flex items-center justify-between">
          <h2 className="text-[14px] font-medium text-neutral-100">Keyboard shortcuts</h2>
          <Button variant="ghost" size="icon-sm" onClick={onClose} aria-label="Close">
            <X className="h-4 w-4" />
          </Button>
        </div>
        <div className="space-y-5">
          {shortcutGroups.map((group) => (
            <div key={group.title}>
              <div className="mb-2 text-[10px] font-medium uppercase tracking-[0.14em] text-neutral-600">
                {group.title}
              </div>
              <div className="space-y-1.5">
                {group.items.map((item) => (
                  <div key={item.keys} className="flex items-center justify-between gap-3">
                    <span className="text-[12px] text-neutral-400">{item.action}</span>
                    <kbd className="shrink-0 rounded border border-neutral-800 bg-neutral-900 px-1.5 py-0.5 font-mono text-[10px] text-neutral-300">
                      {item.keys}
                    </kbd>
                  </div>
                ))}
              </div>
            </div>
          ))}
        </div>
      </div>
    </div>
  );
}

export function AppShell() {
  const open = useUiStore((state) => state.sidebarOpen);
  const setOpen = useUiStore((state) => state.setSidebarOpen);
  const maintenance = useAuthStore((state) => state.panel.maintenance);
  const permissions = useAuthStore((state) => state.permissions);
  const location = useLocation();
  const navigate = useNavigate();
  const [paletteOpen, setPaletteOpen] = useState(false);
  const [shortcutsOpen, setShortcutsOpen] = useState(false);

  useEffect(() => {
    setOpen(false);
  }, [location.pathname, setOpen]);

  useEffect(() => {
    let lastG = 0;
    const handler = (event: KeyboardEvent) => {
      if ((event.metaKey || event.ctrlKey) && event.key.toLowerCase() === "k") {
        event.preventDefault();
        setPaletteOpen((current) => !current);
        return;
      }
      if (event.key === "Escape") {
        setShortcutsOpen(false);
        return;
      }
      const target = event.target as HTMLElement | null;
      const typing =
        target instanceof HTMLInputElement ||
        target instanceof HTMLTextAreaElement ||
        target instanceof HTMLSelectElement ||
        Boolean(target?.isContentEditable);
      if (typing || event.metaKey || event.ctrlKey || event.altKey) return;

      if (event.key === "?") {
        event.preventDefault();
        setShortcutsOpen((current) => !current);
        return;
      }
      if (event.key === "/") {
        const search = document.querySelector<HTMLInputElement>("[data-global-search]");
        if (search) {
          event.preventDefault();
          search.focus();
          search.select();
        }
        return;
      }
      if (event.key.toLowerCase() === "g") {
        lastG = Date.now();
        return;
      }
      if (Date.now() - lastG < 900) {
        const key = event.key.toLowerCase();
        if (key === "d") {
          lastG = 0;
          navigate("/");
        } else if (key === "a") {
          lastG = 0;
          navigate("/account");
        } else if (key === "s" && permissions.admin) {
          lastG = 0;
          navigate("/admin/servers");
        } else if (key === "u" && permissions.admin) {
          lastG = 0;
          navigate("/admin/users");
        }
      }
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [navigate, permissions.admin]);

  return (
    <div className="min-h-screen bg-background">
      <aside
        className={cn(
          "fixed inset-y-0 left-0 z-40 w-60 border-r border-neutral-900 bg-sidebar transition-transform duration-200 lg:translate-x-0",
          open ? "translate-x-0" : "-translate-x-full",
        )}
      >
        <Sidebar onSearch={() => setPaletteOpen(true)} onShortcuts={() => setShortcutsOpen(true)} />
      </aside>

      {open ? (
        <button
          aria-label="Close navigation"
          className="fixed inset-0 z-30 bg-black/60 lg:hidden"
          onClick={() => setOpen(false)}
        />
      ) : null}

      <div className="lg:pl-60">
        <header className="sticky top-0 z-20 flex h-14 items-center justify-between border-b border-neutral-900 bg-background/90 px-4 backdrop-blur lg:hidden">
          <div className="flex items-center gap-2">
            <Button
              variant="ghost"
              size="icon-sm"
              onClick={() => setOpen(true)}
              aria-label="Open navigation"
            >
              <Menu className="h-4 w-4" />
            </Button>
            <Logo compact />
          </div>
          <div className="flex items-center gap-1">
            <NotificationBell />
            <Button
              variant="ghost"
              size="icon-sm"
              onClick={() => setPaletteOpen(true)}
              aria-label="Search"
            >
              <Search className="h-4 w-4" />
            </Button>
            <Button variant="ghost" size="icon-sm" onClick={() => setOpen(!open)} aria-label="Toggle navigation">
              {open ? <X className="h-4 w-4" /> : null}
            </Button>
          </div>
        </header>

        <main className="mx-auto w-full max-w-[1440px] px-4 py-6 sm:px-6 lg:px-8 lg:py-8">
          <AnnouncementBanner />
          {maintenance ? (
            <div className="mb-6 flex items-start gap-2 rounded-md border border-amber-900/60 bg-amber-950/20 px-3 py-2.5 text-xs text-amber-300">
              <ShieldAlert className="mt-0.5 h-3.5 w-3.5 shrink-0" />
              <span>
                Maintenance mode is enabled. Non-administrator requests are restricted until it is
                disabled in panel settings.
              </span>
            </div>
          ) : null}
          <Outlet />
        </main>
      </div>
      <CommandPalette open={paletteOpen} onOpenChange={setPaletteOpen} />
      {shortcutsOpen ? <ShortcutsOverlay onClose={() => setShortcutsOpen(false)} /> : null}
    </div>
  );
}
