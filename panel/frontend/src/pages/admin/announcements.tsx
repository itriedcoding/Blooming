import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Megaphone, Pencil, Plus, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { ApiError } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/utils";
import {
  adminSupportApi,
  type Announcement,
  type AnnouncementLevel,
} from "@/lib/features/support";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  ConfirmDialog,
  EmptyState,
  ErrorNotice,
  LoadingTable,
  PageHeader,
  Pagination,
} from "@/components/common";

function message(error: unknown): string {
  return error instanceof ApiError ? error.message : "The announcement request failed.";
}

const levelTone: Record<string, "info" | "warning" | "danger"> = {
  info: "info",
  warning: "warning",
  critical: "danger",
};

export default function AdminAnnouncementsPage() {
  const queryClient = useQueryClient();
  const [page, setPage] = useState(1);
  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<Announcement | null>(null);
  const [title, setTitle] = useState("");
  const [body, setBody] = useState("");
  const [level, setLevel] = useState<AnnouncementLevel>("info");
  const [active, setActive] = useState(true);
  const [endsAt, setEndsAt] = useState("");

  const announcements = useQuery({
    queryKey: ["admin-announcements", page],
    queryFn: () => adminSupportApi.announcements({ page, per_page: 25 }),
  });

  const startCreate = () => {
    setEditing(null);
    setTitle("");
    setBody("");
    setLevel("info");
    setActive(true);
    setEndsAt("");
    setOpen(true);
  };

  const startEdit = (item: Announcement) => {
    setEditing(item);
    setTitle(item.title);
    setBody(item.body);
    setLevel((item.level as AnnouncementLevel) ?? "info");
    setActive(item.active);
    setEndsAt(item.ends_at ? item.ends_at.slice(0, 16) : "");
    setOpen(true);
  };

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["admin-announcements"] });
    void queryClient.invalidateQueries({ queryKey: ["announcements"] });
  };

  const save = useMutation({
    mutationFn: () => {
      const iso = endsAt ? new Date(endsAt).toISOString() : null;
      if (editing) {
        return adminSupportApi.updateAnnouncement(editing.id, {
          title: title.trim(),
          body: body.trim(),
          level,
          active,
          ends_at: iso,
          clear_ends_at: iso === null,
        });
      }
      return adminSupportApi.createAnnouncement({
        title: title.trim(),
        body: body.trim(),
        level,
        active,
        ends_at: iso,
      });
    },
    onSuccess: () => {
      toast.success(editing ? "Announcement updated" : "Announcement published");
      setOpen(false);
      invalidate();
    },
    onError: (error) => toast.error(message(error)),
  });

  const toggle = useMutation({
    mutationFn: (item: Announcement) =>
      adminSupportApi.updateAnnouncement(item.id, { active: !item.active }),
    onSuccess: () => {
      toast.success("Visibility updated");
      invalidate();
    },
    onError: (error) => toast.error(message(error)),
  });

  const remove = useMutation({
    mutationFn: (item: Announcement) => adminSupportApi.deleteAnnouncement(item.id),
    onSuccess: () => {
      toast.success("Announcement deleted");
      invalidate();
    },
    onError: (error) => toast.error(message(error)),
  });

  const list = announcements.data?.data ?? [];
  const meta = announcements.data?.meta;
  const now = Date.now();

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Announcements"
        description="Short broadcasts shown at the top of every panel page. Publishing also sends an in-panel notification."
        actions={
          <Button size="sm" onClick={startCreate}>
            <Plus className="h-3.5 w-3.5" /> New announcement
          </Button>
        }
      />

      <Card>
        {announcements.isLoading ? (
          <LoadingTable rows={4} columns={4} />
        ) : announcements.isError ? (
          <div className="p-3">
            <ErrorNotice message={message(announcements.error)} />
          </div>
        ) : list.length === 0 ? (
          <EmptyState
            icon={<Megaphone className="h-7 w-7" />}
            title="No announcements"
            description="Announce maintenance windows or policy changes here — active entries render as a banner for everyone."
            action={
              <Button size="sm" onClick={startCreate}>
                Create the first announcement
              </Button>
            }
          />
        ) : (
          <div className="divide-y divide-neutral-900">
            {list.map((item) => {
              const expired = item.ends_at ? new Date(item.ends_at).getTime() <= now : false;
              return (
                <div key={item.id} className="flex flex-col gap-2 px-4 py-3 sm:flex-row sm:items-start sm:justify-between">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="truncate text-[13px] font-medium text-neutral-100">
                        {item.title}
                      </span>
                      <Badge variant={levelTone[item.level] ?? "outline"}>{item.level}</Badge>
                      {item.active && !expired ? (
                        <Badge variant="success">Live</Badge>
                      ) : (
                        <Badge variant="muted">{expired ? "Expired" : "Hidden"}</Badge>
                      )}
                    </div>
                    <p className="mt-1 line-clamp-2 max-w-2xl whitespace-pre-wrap text-[11.5px] leading-relaxed text-neutral-500">
                      {item.body}
                    </p>
                    <div className="mt-1 flex flex-wrap items-center gap-x-3 gap-y-1 text-[10px] text-neutral-700">
                      <span>by {item.creator_name ?? "system"}</span>
                      <span>created {formatRelative(item.created_at)}</span>
                      {item.ends_at ? (
                        <span title={formatDateTime(item.ends_at)}>
                          ends {formatRelative(item.ends_at)}
                        </span>
                      ) : (
                        <span>no end date</span>
                      )}
                    </div>
                  </div>

                  <div className="flex shrink-0 items-center gap-1">
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={toggle.isPending}
                      onClick={() => toggle.mutate(item)}
                    >
                      {item.active ? "Hide" : "Show"}
                    </Button>
                    <Button variant="ghost" size="sm" onClick={() => startEdit(item)}>
                      <Pencil className="h-3.5 w-3.5" /> Edit
                    </Button>
                    <ConfirmDialog
                      title="Delete announcement"
                      description={`Delete “${item.title}”? It disappears from every panel page immediately.`}
                      confirmLabel="Delete"
                      pending={remove.isPending}
                      onConfirm={() => remove.mutate(item)}
                      trigger={
                        <Button variant="ghost" size="sm">
                          <Trash2 className="h-3.5 w-3.5" />
                        </Button>
                      }
                    />
                  </div>
                </div>
              );
            })}
          </div>
        )}

        {meta ? (
          <Pagination page={meta.page} pages={meta.pages} total={meta.total} onPage={setPage} />
        ) : null}
      </Card>

      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent className="max-w-lg">
          <DialogHeader>
            <DialogTitle>{editing ? "Edit announcement" : "New announcement"}</DialogTitle>
            <DialogDescription>
              Keep it short. The body is shown as-is in the banner and in notifications.
            </DialogDescription>
          </DialogHeader>
          <form
            className="space-y-3"
            onSubmit={(event) => {
              event.preventDefault();
              save.mutate();
            }}
          >
            <div className="space-y-1.5">
              <Label htmlFor="announcement-title">Title</Label>
              <Input
                id="announcement-title"
                value={title}
                onChange={(event) => setTitle(event.target.value)}
                maxLength={140}
                minLength={4}
                required
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="announcement-body">Body</Label>
              <Textarea
                id="announcement-body"
                value={body}
                onChange={(event) => setBody(event.target.value)}
                rows={4}
                maxLength={4000}
                minLength={5}
                required
              />
            </div>
            <div className="grid grid-cols-2 gap-3">
              <div className="space-y-1.5">
                <Label>Level</Label>
                <Select value={level} onValueChange={(value) => setLevel(value as AnnouncementLevel)}>
                  <SelectTrigger className="h-9 text-[13px]">
                    <SelectValue />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="info">Info</SelectItem>
                    <SelectItem value="warning">Warning</SelectItem>
                    <SelectItem value="critical">Critical</SelectItem>
                  </SelectContent>
                </Select>
              </div>
              <div className="space-y-1.5">
                <Label htmlFor="announcement-ends">Ends at (optional)</Label>
                <Input
                  id="announcement-ends"
                  type="datetime-local"
                  value={endsAt}
                  onChange={(event) => setEndsAt(event.target.value)}
                />
              </div>
            </div>
            <div className="flex items-center justify-between rounded border border-neutral-900 px-3 py-2">
              <div>
                <div className="text-[12px] text-neutral-200">Published</div>
                <div className="text-[10.5px] text-neutral-600">
                  Active announcements render in the panel banner and notify every user.
                </div>
              </div>
              <Switch checked={active} onCheckedChange={setActive} />
            </div>
            <DialogFooter>
              <Button type="button" variant="secondary" size="sm" onClick={() => setOpen(false)}>
                Cancel
              </Button>
              <Button type="submit" size="sm" disabled={save.isPending}>
                {save.isPending ? "Saving…" : editing ? "Save changes" : "Publish"}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </div>
  );
}
