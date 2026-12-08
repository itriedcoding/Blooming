import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Pencil, Plus, Trash2, Users } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/utils";
import type { Subuser } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Card } from "@/components/ui/card";
import { Checkbox } from "@/components/ui/checkbox";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Table,
  TableBody,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@/components/ui/table";
import {
  ConfirmDialog,
  EmptyState,
  ErrorNotice,
  LoadingTable,
  PageHeader,
  Spinner,
} from "@/components/common";
import { useServer } from "./layout";

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "The request failed.";
}

const permissionGroups = [
  {
    label: "Power",
    permissions: ["control.start", "control.stop", "control.restart", "control.kill"],
  },
  {
    label: "Console",
    permissions: ["control.console"],
  },
  {
    label: "Files",
    permissions: [
      "file.read",
      "file.create",
      "file.update",
      "file.delete",
      "file.archive",
      "file.sftp",
    ],
  },
  {
    label: "Backups",
    permissions: [
      "backup.read",
      "backup.create",
      "backup.restore",
      "backup.download",
      "backup.delete",
    ],
  },
  {
    label: "Schedules",
    permissions: ["schedule.read", "schedule.create", "schedule.update", "schedule.delete"],
  },
  {
    label: "Startup",
    permissions: ["startup.read", "startup.update"],
  },
  {
    label: "Network",
    permissions: ["allocation.read", "allocation.create", "allocation.delete"],
  },
  {
    label: "Databases",
    permissions: ["database.read", "database.create", "database.delete"],
  },
  {
    label: "Monitoring",
    permissions: ["insight.read", "alert.read", "alert.update"],
  },
  {
    label: "Automation",
    permissions: [
      "snippet.read",
      "snippet.update",
      "preset.read",
      "preset.update",
      "backup.policy",
      "webhook.read",
      "webhook.update",
      "activity.read",
    ],
  },
  {
    label: "Settings & users",
    permissions: [
      "settings.rename",
      "user.read",
      "user.create",
      "user.update",
      "user.delete",
    ],
  },
];

const permissionLabels: Record<string, string> = {
  "control.console": "Open console",
  "control.start": "Start server",
  "control.stop": "Stop server",
  "control.restart": "Restart server",
  "control.kill": "Kill server",
  "file.read": "Read files",
  "file.create": "Create files",
  "file.update": "Edit files",
  "file.delete": "Delete files",
  "file.archive": "Compress and extract",
  "file.sftp": "Use SFTP",
  "backup.read": "View backups",
  "backup.create": "Create backups",
  "backup.restore": "Restore backups",
  "backup.download": "Download backups",
  "backup.delete": "Delete backups",
  "schedule.read": "View schedules",
  "schedule.create": "Create schedules",
  "schedule.update": "Edit schedules",
  "schedule.delete": "Delete schedules",
  "startup.read": "View startup",
  "startup.update": "Change startup",
  "allocation.read": "View allocations",
  "allocation.create": "Add allocations",
  "allocation.delete": "Remove allocations",
  "settings.rename": "Rename server",
  "database.read": "View databases",
  "database.create": "Create databases",
  "database.delete": "Delete databases",
  "insight.read": "View insights",
  "alert.read": "View alerts",
  "alert.update": "Manage alert rules",
  "snippet.read": "View snippets and history",
  "snippet.update": "Manage snippets and history",
  "preset.read": "View startup presets",
  "preset.update": "Manage startup presets",
  "backup.policy": "Manage backup retention",
  "webhook.read": "View webhooks",
  "webhook.update": "Manage webhooks",
  "activity.read": "View activity log",
  "user.read": "View subusers",
  "user.create": "Add subusers",
  "user.update": "Edit subusers",
  "user.delete": "Remove subusers",
};

const defaultPermissions = [
  "control.console",
  "control.start",
  "control.stop",
  "control.restart",
];

function displayName(subuser: Subuser): string {
  return `${subuser.name_first} ${subuser.name_last}`.trim() || subuser.username;
}

export default function SubusersPage() {
  const { server, can } = useServer();
  const uuid = server.uuid;
  const queryClient = useQueryClient();
  const [dialogOpen, setDialogOpen] = useState(false);
  const [editing, setEditing] = useState<Subuser | null>(null);
  const [email, setEmail] = useState("");
  const [permissions, setPermissions] = useState<string[]>(defaultPermissions);

  const subusers = useQuery({
    queryKey: ["server-subusers", uuid],
    queryFn: async () => (await api.client.subusers(uuid)).data,
    enabled: can("user.read"),
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["server-subusers", uuid] });
    void queryClient.invalidateQueries({ queryKey: ["activity", uuid] });
  };

  const save = useMutation({
    mutationFn: () => {
      if (editing) {
        return api.client.updateSubuser(uuid, editing.id, permissions);
      }
      return api.client.addSubuser(uuid, { email: email.trim(), permissions });
    },
    onSuccess: (_result, _variables) => {
      toast.success(editing ? "Subuser permissions updated" : "Subuser added");
      setDialogOpen(false);
      setEditing(null);
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const remove = useMutation({
    mutationFn: (id: string) => api.client.removeSubuser(uuid, id),
    onSuccess: () => {
      toast.success("Subuser removed");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const grantableGroups = permissionGroups
    .map((group) => ({
      ...group,
      permissions: group.permissions.filter((permission) => can(permission)),
    }))
    .filter((group) => group.permissions.length > 0);

  const openAdd = () => {
    setEditing(null);
    setEmail("");
    setPermissions(defaultPermissions.filter((permission) => can(permission)));
    setDialogOpen(true);
  };

  const openEdit = (subuser: Subuser) => {
    setEditing(subuser);
    setEmail(subuser.email);
    setPermissions(subuser.permissions.filter((permission) => can(permission)));
    setDialogOpen(true);
  };

  const togglePermission = (permission: string, enabled: boolean) => {
    setPermissions((current) =>
      enabled
        ? Array.from(new Set([...current, permission]))
        : current.filter((value) => value !== permission),
    );
  };

  const list = subusers.data ?? [];
  const canAdd = can("user.create");
  const canEdit = can("user.update");
  const canDelete = can("user.delete");

  return (
    <div>
      <PageHeader
        eyebrow="Access"
        title="Subusers"
        description="Give other panel accounts scoped access to this server. Owners and administrators keep full access."
        actions={
          canAdd ? (
            <Button size="sm" onClick={openAdd}>
              <Plus className="h-3.5 w-3.5" /> Add subuser
            </Button>
          ) : undefined
        }
      />

      <Card>
        {subusers.isLoading ? (
          <LoadingTable rows={5} columns={4} />
        ) : subusers.isError ? (
          <div className="p-4">
            <ErrorNotice message={errorMessage(subusers.error)} />
          </div>
        ) : list.length === 0 ? (
          <EmptyState
            icon={<Users className="h-7 w-7" />}
            title="No subusers yet"
            description="Add a panel account by email and choose exactly which server actions it can perform."
            action={
              canAdd ? (
                <Button size="sm" onClick={openAdd}>
                  <Plus className="h-3.5 w-3.5" /> Add subuser
                </Button>
              ) : undefined
            }
          />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>User</TableHead>
                <TableHead>Permissions</TableHead>
                <TableHead className="w-32">Added</TableHead>
                <TableHead className="w-24 text-right">Actions</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((subuser) => (
                <TableRow key={subuser.id}>
                  <TableCell>
                    <div className="text-[12.5px] font-medium text-neutral-100">
                      {displayName(subuser)}
                    </div>
                    <div className="text-[10.5px] text-neutral-600">
                      {subuser.username} · {subuser.email}
                    </div>
                  </TableCell>
                  <TableCell>
                    {subuser.permissions.length === 0 ? (
                      <span className="text-[11px] text-neutral-600">No permissions</span>
                    ) : (
                      <div className="flex max-w-xl flex-wrap gap-1">
                        {subuser.permissions.slice(0, 6).map((permission) => (
                          <Badge key={permission} variant="outline" className="font-normal">
                            {permissionLabels[permission] ?? permission}
                          </Badge>
                        ))}
                        {subuser.permissions.length > 6 ? (
                          <Badge variant="outline" className="font-normal">
                            +{subuser.permissions.length - 6} more
                          </Badge>
                        ) : null}
                      </div>
                    )}
                  </TableCell>
                  <TableCell
                    className="text-[10.5px] text-neutral-600"
                    title={formatDateTime(subuser.created_at)}
                  >
                    {formatRelative(subuser.created_at)}
                  </TableCell>
                  <TableCell>
                    <div className="flex justify-end gap-1">
                      {canEdit ? (
                        <Button
                          variant="ghost"
                          size="icon-sm"
                          title="Edit permissions"
                          aria-label="Edit permissions"
                          onClick={() => openEdit(subuser)}
                        >
                          <Pencil className="h-3.5 w-3.5" />
                        </Button>
                      ) : null}
                      {canDelete ? (
                        <ConfirmDialog
                          title="Remove subuser"
                          description={`Remove ${displayName(subuser)} from this server? Their account stays intact.`}
                          confirmLabel="Remove"
                          destructive
                          pending={remove.isPending}
                          onConfirm={() => remove.mutate(subuser.id)}
                          trigger={
                            <Button
                              variant="ghost"
                              size="icon-sm"
                              title="Remove subuser"
                              aria-label="Remove subuser"
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </Button>
                          }
                        />
                      ) : null}
                    </div>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Card>

      <Dialog
        open={dialogOpen}
        onOpenChange={(open) => {
          setDialogOpen(open);
          if (!open) setEditing(null);
        }}
      >
        <DialogContent className="max-h-[85vh] max-w-2xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{editing ? "Edit subuser" : "Add subuser"}</DialogTitle>
            <DialogDescription>
              {editing
                ? `Choose the actions ${displayName(editing)} can perform on this server.`
                : "The account must already exist in the panel. Enter its email address."}
            </DialogDescription>
          </DialogHeader>
          <form
            className="space-y-4"
            onSubmit={(event) => {
              event.preventDefault();
              if (!save.isPending && (editing || email.trim())) save.mutate();
            }}
          >
            <div className="space-y-1.5">
              <Label htmlFor="subuser-email">Account email</Label>
              <Input
                id="subuser-email"
                type="email"
                value={email}
                readOnly={Boolean(editing)}
                onChange={(event) => setEmail(event.target.value)}
                placeholder="user@example.com"
                required={!editing}
              />
            </div>

            <div className="space-y-3">
              <div className="flex items-center justify-between gap-2">
                <Label>Permissions</Label>
                <div className="flex gap-1">
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    className="h-6 px-2 text-[10px]"
                    onClick={() =>
                      setPermissions(
                        Array.from(new Set(grantableGroups.flatMap((group) => group.permissions))),
                      )
                    }
                  >
                    Select all
                  </Button>
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    className="h-6 px-2 text-[10px]"
                    onClick={() => setPermissions([])}
                  >
                    Clear
                  </Button>
                </div>
              </div>
              <div className="grid gap-3 sm:grid-cols-2">
                {grantableGroups.map((group) => (
                  <div key={group.label} className="rounded border border-neutral-900 p-2.5">
                    <div className="mb-2 text-[10px] font-medium uppercase tracking-[0.1em] text-neutral-600">
                      {group.label}
                    </div>
                    <div className="space-y-1.5">
                      {group.permissions.map((permission) => (
                        <label
                          key={permission}
                          className="flex cursor-pointer items-center gap-2 text-[11.5px] text-neutral-300"
                        >
                          <Checkbox
                            checked={permissions.includes(permission)}
                            onCheckedChange={(checked) => togglePermission(permission, checked === true)}
                          />
                          {permissionLabels[permission] ?? permission}
                        </label>
                      ))}
                    </div>
                  </div>
                ))}
              </div>
            </div>

            <DialogFooter>
              <Button
                type="button"
                variant="ghost"
                size="sm"
                onClick={() => setDialogOpen(false)}
                disabled={save.isPending}
              >
                Cancel
              </Button>
              <Button
                type="submit"
                size="sm"
                disabled={save.isPending || (!editing && !email.trim())}
              >
                {save.isPending ? <Spinner /> : null}
                {editing ? "Save permissions" : "Add subuser"}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </div>
  );
}
