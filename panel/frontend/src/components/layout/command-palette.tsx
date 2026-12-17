import { useEffect, useMemo, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useQuery } from "@tanstack/react-query";
import {
  CornerDownLeft,
  Gauge,
  LayoutDashboard,
  Network,
  Package,
  ScrollText,
  Search,
  Server,
  Settings,
  Ticket,
  UserRound,
  Users,
} from "lucide-react";
import { api } from "@/lib/api";
import { cn } from "@/lib/utils";
import type { ServerSummary } from "@/lib/types";
import { EMPTY_SEARCH, searchApi } from "@/lib/features/search";
import { useAuthStore } from "@/stores/auth";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";

interface PaletteProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

interface PaletteEntry {
  key: string;
  label: string;
  description: string;
  to: string;
  section: string;
  icon: typeof LayoutDashboard;
}

const pageEntries: PaletteEntry[] = [
  {
    key: "page-overview",
    label: "Overview",
    description: "Your servers and resource usage",
    to: "/",
    section: "Pages",
    icon: LayoutDashboard,
  },
  {
    key: "page-account",
    label: "Account",
    description: "Profile, appearance, and security settings",
    to: "/account",
    section: "Pages",
    icon: UserRound,
  },
];

const adminEntries: PaletteEntry[] = [
  {
    key: "admin-overview",
    label: "Admin overview",
    description: "Panel health and activity",
    to: "/admin",
    section: "Administration",
    icon: Gauge,
  },
  {
    key: "admin-servers",
    label: "Servers",
    description: "Manage every server",
    to: "/admin/servers",
    section: "Administration",
    icon: Server,
  },
  {
    key: "admin-nodes",
    label: "Nodes",
    description: "Daemon nodes and allocations",
    to: "/admin/nodes",
    section: "Administration",
    icon: Network,
  },
  {
    key: "admin-eggs",
    label: "Egg library",
    description: "Server templates and variables",
    to: "/admin/eggs",
    section: "Administration",
    icon: Package,
  },
  {
    key: "admin-users",
    label: "Users",
    description: "Accounts, limits, and suspensions",
    to: "/admin/users",
    section: "Administration",
    icon: Users,
  },
  {
    key: "admin-audit",
    label: "Audit log",
    description: "Recent administrative activity",
    to: "/admin/audit",
    section: "Administration",
    icon: ScrollText,
  },
  {
    key: "admin-settings",
    label: "Panel settings",
    description: "Registration, mail, and maintenance",
    to: "/admin/settings",
    section: "Administration",
    icon: Settings,
  },
];

function serverEntry(server: ServerSummary): PaletteEntry {
  const allocation = server.allocation;
  return {
    key: `server-${server.uuid}`,
    label: server.name,
    description: `${server.node.name} · ${allocation.ip}:${allocation.port}`,
    to: `/servers/${server.uuid}`,
    section: "Servers",
    icon: Server,
  };
}

export function CommandPalette({ open, onOpenChange }: PaletteProps) {
  const navigate = useNavigate();
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const [query, setQuery] = useState("");
  const [debounced, setDebounced] = useState("");
  const [active, setActive] = useState(0);
  const permissions = useAuthStore((state) => state.permissions);

  const servers = useQuery({
    queryKey: ["servers"],
    queryFn: async () => (await api.client.servers()).data,
    staleTime: 30_000,
  });

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setDebounced("");
    setActive(0);
    const frame = requestAnimationFrame(() => inputRef.current?.focus());
    return () => cancelAnimationFrame(frame);
  }, [open]);

  useEffect(() => {
    const term = query.trim();
    if (term.length < 2) {
      setDebounced("");
      return;
    }
    const timer = window.setTimeout(() => setDebounced(term), 250);
    return () => window.clearTimeout(timer);
  }, [query]);

  const searchTerm = debounced.slice(0, 100);
  const globalSearch = useQuery({
    queryKey: ["global-search", searchTerm],
    queryFn: async ({ signal }) => (await searchApi.search(searchTerm, signal)).data,
    enabled: open && searchTerm.length >= 2,
    staleTime: 15_000,
    retry: false,
  });

  const entries = useMemo(() => {
    const normalized = query.trim().toLowerCase();
    const pages = [...pageEntries, ...(permissions.admin ? adminEntries : [])];
    const serverEntries = (servers.data ?? []).map(serverEntry);
    const matches = (entry: PaletteEntry) =>
      !normalized ||
      `${entry.label} ${entry.description}`.toLowerCase().includes(normalized) ||
      entry.to.toLowerCase().includes(normalized);

    const matchedPages = pages.filter(matches);
    const matchedServers = serverEntries
      .filter(matches)
      .sort((a, b) => a.label.localeCompare(b.label))
      .slice(0, normalized ? 12 : 5);
    const base = [...matchedPages, ...matchedServers];

    if (searchTerm.length < 2 || !globalSearch.data) return base;

    const results = globalSearch.data;
    const seenServers = new Set(
      base.filter((entry) => entry.section === "Servers").map((entry) => entry.to),
    );
    const isAdmin = permissions.admin;
    const extra: PaletteEntry[] = [
      ...results.servers
        .filter((server) => !seenServers.has(`/servers/${server.uuid}`))
        .map((server) => ({
          key: `search-server-${server.uuid}`,
          label: server.name,
          description: `${server.node_name} · ${server.suspended ? "suspended" : server.status}`,
          to: `/servers/${server.uuid}`,
          section: "Servers",
          icon: Server,
        })),
      ...results.tickets.map((ticket) => ({
        key: `search-ticket-${ticket.uuid}`,
        label: ticket.subject,
        description: `Ticket · ${ticket.status} · ${ticket.owner_username}`,
        to: isAdmin ? "/admin/support" : "/support",
        section: "Tickets",
        icon: Ticket,
      })),
      ...results.users.map((user) => ({
        key: `search-user-${user.id}`,
        label: user.name,
        description: `${user.username} · ${user.email}`,
        to: "/admin/users",
        section: "Users",
        icon: UserRound,
      })),
      ...results.eggs.map((egg) => ({
        key: `search-egg-${egg.id}`,
        label: egg.name,
        description: "Egg template",
        to: `/admin/eggs/${egg.id}`,
        section: "Eggs",
        icon: Package,
      })),
      ...results.nodes.map((node) => ({
        key: `search-node-${node.id}`,
        label: node.name,
        description: `${node.fqdn}${node.maintenance ? " · maintenance" : ""}`,
        to: `/admin/nodes/${node.id}`,
        section: "Nodes",
        icon: Network,
      })),
    ];
    return [...base, ...extra];
  }, [query, permissions.admin, servers.data, searchTerm, globalSearch.data]);

  const searching = query.trim().length >= 2 && (searchTerm.length < 2 || globalSearch.isFetching);
  const totalResults = useMemo(() => {
    const data = globalSearch.data ?? EMPTY_SEARCH;
    return (
      data.servers.length +
      data.tickets.length +
      data.users.length +
      data.eggs.length +
      data.nodes.length
    );
  }, [globalSearch.data]);

  useEffect(() => {
    setActive((current) => Math.min(current, Math.max(entries.length - 1, 0)));
  }, [entries.length]);

  useEffect(() => {
    const element = listRef.current?.querySelector<HTMLElement>(`[data-index="${active}"]`);
    element?.scrollIntoView({ block: "nearest" });
  }, [active]);

  const choose = (entry: PaletteEntry | undefined) => {
    if (!entry) return;
    onOpenChange(false);
    navigate(entry.to);
  };

  let section = "";

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="max-w-xl gap-0 overflow-hidden border-neutral-800 bg-popover p-0">
        <DialogHeader className="sr-only">
          <DialogTitle>Search the panel</DialogTitle>
          <DialogDescription>Find a page or server and open it.</DialogDescription>
        </DialogHeader>
        <div className="flex items-center gap-2.5 border-b border-neutral-800 px-3.5">
          <Search className="h-3.5 w-3.5 shrink-0 text-neutral-600" />
          <input
            ref={inputRef}
            value={query}
            onChange={(event) => {
              setQuery(event.target.value);
              setActive(0);
            }}
            onKeyDown={(event) => {
              if (event.key === "ArrowDown") {
                event.preventDefault();
                setActive((current) => (entries.length ? (current + 1) % entries.length : 0));
              } else if (event.key === "ArrowUp") {
                event.preventDefault();
                setActive((current) =>
                  entries.length ? (current - 1 + entries.length) % entries.length : 0,
                );
              } else if (event.key === "Enter") {
                event.preventDefault();
                choose(entries[active]);
              }
            }}
            placeholder="Search servers, pages, and settings…"
            aria-label="Search servers, pages, and settings"
            className="h-12 min-w-0 flex-1 bg-transparent text-[13px] text-neutral-100 outline-none placeholder:text-neutral-600"
          />
          <kbd className="rounded border border-neutral-800 px-1.5 py-0.5 font-mono text-[9px] text-neutral-600">
            esc
          </kbd>
        </div>

        <div ref={listRef} className="max-h-[min(26rem,55vh)] overflow-y-auto p-1.5">
          {entries.length === 0 ? (
            <div className="px-3 py-10 text-center text-[11.5px] text-neutral-600">
              {servers.isLoading || searching
                ? "Searching…"
                : "No matching servers, pages, or records."}
            </div>
          ) : (
            entries.map((entry, index) => {
              const showSection = entry.section !== section;
              section = entry.section;
              const Icon = entry.icon;
              return (
                <div key={entry.key}>
                  {showSection ? (
                    <div className="px-2 pb-1 pt-2.5 text-[9px] font-medium uppercase tracking-[0.14em] text-neutral-700">
                      {entry.section}
                    </div>
                  ) : null}
                  <button
                    type="button"
                    data-index={index}
                    onMouseEnter={() => setActive(index)}
                    onClick={() => choose(entry)}
                    className={cn(
                      "flex w-full items-center gap-2.5 rounded px-2 py-2 text-left transition-colors",
                      active === index
                        ? "bg-neutral-800/80 text-neutral-100"
                        : "text-neutral-400 hover:bg-neutral-900",
                    )}
                  >
                    <span className="flex h-6 w-6 shrink-0 items-center justify-center rounded border border-neutral-800 bg-neutral-950">
                      <Icon className="h-3 w-3" />
                    </span>
                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-[12px]">{entry.label}</span>
                      <span className="block truncate text-[9.5px] text-neutral-600">
                        {entry.description}
                      </span>
                    </span>
                    {active === index ? (
                      <CornerDownLeft className="h-3 w-3 shrink-0 text-neutral-600" />
                    ) : null}
                  </button>
                </div>
              );
            })
          )}
        </div>

        <div className="flex items-center justify-between border-t border-neutral-900 px-3.5 py-2 text-[9.5px] text-neutral-700">
          <span>↑↓ to navigate · ↵ to open</span>
          <span>
            {searchTerm.length >= 2
              ? searching
                ? "Searching…"
                : `${totalResults} result${totalResults === 1 ? "" : "s"}`
              : `${servers.data?.length ?? 0} servers`}
          </span>
        </div>
      </DialogContent>
    </Dialog>
  );
}
