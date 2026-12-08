import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Bell, Megaphone, X } from "lucide-react";
import { useNavigate } from "react-router-dom";
import { cn, formatRelative } from "@/lib/utils";
import { supportApi, type PanelNotification } from "@/lib/features/support";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

export function NotificationBell() {
  const navigate = useNavigate();
  const queryClient = useQueryClient();

  const notifications = useQuery({
    queryKey: ["notifications"],
    queryFn: () => supportApi.notifications({ page: 1, per_page: 8 }),
    refetchInterval: 30_000,
  });

  const invalidate = () => queryClient.invalidateQueries({ queryKey: ["notifications"] });

  const read = useMutation({
    mutationFn: (id: number) => supportApi.readNotification(id),
    onSuccess: invalidate,
  });

  const readAll = useMutation({
    mutationFn: () => supportApi.readAllNotifications(),
    onSuccess: invalidate,
  });

  const remove = useMutation({
    mutationFn: (id: number) => supportApi.deleteNotification(id),
    onSuccess: invalidate,
  });

  const list = notifications.data?.data ?? [];
  const unread = notifications.data?.meta.unread ?? 0;

  const open = (item: PanelNotification) => {
    if (!item.read_at) read.mutate(item.id);
    if (item.link) navigate(item.link);
  };

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button
          variant="ghost"
          size="icon-sm"
          className="relative"
          aria-label={unread > 0 ? `Notifications, ${unread} unread` : "Notifications"}
        >
          <Bell className="h-4 w-4" />
          {unread > 0 ? (
            <span className="absolute right-1 top-1 flex min-w-[14px] items-center justify-center rounded-full bg-primary px-1 text-[8.5px] font-semibold leading-[14px] text-primary-foreground">
              {unread > 9 ? "9+" : unread}
            </span>
          ) : null}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-80 p-0">
        <div className="flex items-center justify-between border-b border-neutral-900 px-2.5 py-2">
          <DropdownMenuLabel className="p-0">
            Notifications{unread > 0 ? ` · ${unread} new` : ""}
          </DropdownMenuLabel>
          {unread > 0 ? (
            <button
              type="button"
              className="text-[10px] text-neutral-500 transition-colors hover:text-neutral-200 disabled:opacity-50"
              disabled={readAll.isPending}
              onClick={() => readAll.mutate()}
            >
              Mark all read
            </button>
          ) : null}
        </div>

        {notifications.isLoading ? (
          <div className="px-3 py-6 text-center text-[11px] text-neutral-600">Loading…</div>
        ) : notifications.isError ? (
          <div className="px-3 py-6 text-center text-[11px] text-neutral-600">
            Notifications are unavailable.
          </div>
        ) : list.length === 0 ? (
          <div className="px-3 py-8 text-center text-[11px] text-neutral-600">
            You're all caught up.
          </div>
        ) : (
          <div className="max-h-80 overflow-y-auto">
            {list.map((item) => (
              <DropdownMenuItem
                key={item.id}
                className="items-start gap-2 px-2.5 py-2"
                onSelect={() => open(item)}
              >
                <span
                  className={cn(
                    "mt-1.5 h-1.5 w-1.5 shrink-0 rounded-full",
                    item.read_at ? "bg-neutral-800" : "bg-primary",
                  )}
                />
                <span className="min-w-0 flex-1">
                  <span className="block truncate text-[12px] text-neutral-200">{item.title}</span>
                  {item.body ? (
                    <span className="mt-0.5 line-clamp-2 block whitespace-pre-wrap text-[10.5px] leading-relaxed text-neutral-500">
                      {item.body}
                    </span>
                  ) : null}
                  <span className="mt-1 block text-[9.5px] text-neutral-700">
                    {formatRelative(item.created_at)} · {item.kind}
                  </span>
                </span>
                <button
                  type="button"
                  aria-label="Dismiss notification"
                  className="mt-0.5 shrink-0 rounded p-1 text-neutral-700 transition-colors hover:bg-neutral-800 hover:text-neutral-300"
                  onClick={(event) => {
                    event.preventDefault();
                    event.stopPropagation();
                    remove.mutate(item.id);
                  }}
                >
                  <X className="h-3 w-3" />
                </button>
              </DropdownMenuItem>
            ))}
          </div>
        )}

        <DropdownMenuSeparator className="my-0" />
        <DropdownMenuItem
          className="justify-center px-2.5 py-2 text-[11px] text-neutral-500"
          onSelect={() => navigate("/support")}
        >
          Open support
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

const bannerTone: Record<string, string> = {
  info: "border-sky-900/60 bg-sky-950/20 text-sky-200",
  warning: "border-amber-900/60 bg-amber-950/20 text-amber-200",
  critical: "border-red-900/60 bg-red-950/20 text-red-200",
};

export function AnnouncementBanner() {
  const queryClient = useQueryClient();

  const announcements = useQuery({
    queryKey: ["announcements"],
    queryFn: () => supportApi.announcements(),
    staleTime: 60_000,
    refetchInterval: 120_000,
  });

  const dismiss = useMutation({
    mutationFn: (id: string) => supportApi.dismissAnnouncement(id),
    onSuccess: () => queryClient.invalidateQueries({ queryKey: ["announcements"] }),
  });

  const list = announcements.data?.data ?? [];
  if (list.length === 0) return null;

  return (
    <div className="mb-5 space-y-2">
      {list.map((item) => (
        <div
          key={item.id}
          role="status"
          className={cn(
            "flex items-start gap-2 rounded-md border px-3 py-2.5 text-xs",
            bannerTone[item.level] ?? bannerTone.info,
          )}
        >
          <Megaphone className="mt-0.5 h-3.5 w-3.5 shrink-0" />
          <div className="min-w-0 flex-1">
            <div className="font-medium">{item.title}</div>
            <p className="mt-0.5 whitespace-pre-wrap leading-relaxed opacity-90">{item.body}</p>
          </div>
          <button
            type="button"
            aria-label="Dismiss announcement"
            className="shrink-0 rounded p-1 opacity-60 transition-opacity hover:opacity-100"
            onClick={() => dismiss.mutate(item.id)}
          >
            <X className="h-3.5 w-3.5" />
          </button>
        </div>
      ))}
    </div>
  );
}
