import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Lock,
  LockOpen,
  LogOut,
  Pencil,
  Plus,
  ShieldCheck,
  Trash2,
  Users as UsersIcon,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { bulkUserAction, type BulkUserAction } from "@/lib/features/adminBulk";
import { systemApi } from "@/lib/features/system";
import { formatDateTime, formatMegabytes, formatRelative } from "@/lib/utils";
import type { User } from "@/lib/types";
import { useAuthStore } from "@/stores/auth";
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
  Pagination,
  SearchField,
  Spinner,
} from "@/components/common";

interface UserFormState {
  username: string;
  email: string;
  name_first: string;
  name_last: string;
  password: string;
  is_admin: boolean;
  root_admin: boolean;
  suspended: boolean;
  server_limit: string;
  memory_limit_mb: string;
  disk_limit_mb: string;
  cpu_limit: string;
}

const emptyForm: UserFormState = {
  username: "",
  email: "",
  name_first: "",
  name_last: "",
  password: "",
  is_admin: false,
  root_admin: false,
  suspended: false,
  server_limit: "5",
  memory_limit_mb: "",
  disk_limit_mb: "",
  cpu_limit: "",
};

function fromUser(user: User): UserFormState {
  return {
    username: user.username,
    email: user.email,
    name_first: user.name_first,
    name_last: user.name_last,
    password: "",
    is_admin: user.is_admin,
    root_admin: user.root_admin,
    suspended: user.suspended,
    server_limit: String(user.server_limit),
    memory_limit_mb: user.memory_limit_mb === null ? "" : String(user.memory_limit_mb),
    disk_limit_mb: user.disk_limit_mb === null ? "" : String(user.disk_limit_mb),
    cpu_limit: user.cpu_limit === null ? "" : String(user.cpu_limit),
  };
}

function optionalNumber(value: string): number | null {
  const trimmed = value.trim();
  if (!trimmed) return null;
  const parsed = Number(trimmed);
  return Number.isFinite(parsed) ? parsed : null;
}

export default function AdminUsersPage() {
  const queryClient = useQueryClient();
  const currentUser = useAuthStore((state) => state.user);
  const isRoot = currentUser?.root_admin ?? false;

  const [page, setPage] = useState(1);
  const [search, setSearch] = useState("");
  const [createOpen, setCreateOpen] = useState(false);
  const [editing, setEditing] = useState<User | null>(null);
  const [form, setForm] = useState<UserFormState>(emptyForm);
  const [selected, setSelected] = useState<string[]>([]);

  useEffect(() => {
    setSelected([]);
  }, [page, search]);

  const users = useQuery({
    queryKey: ["admin-users", page, search],
    queryFn: async () => api.admin.users({ page, per_page: 20, search }),
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["admin-users"] });
    void queryClient.invalidateQueries({ queryKey: ["admin-stats"] });
  };

  const createUser = useMutation({
    mutationFn: () =>
      api.admin.createUser({
        username: form.username.trim(),
        email: form.email.trim(),
        name_first: form.name_first.trim(),
        name_last: form.name_last.trim(),
        password: form.password,
        is_admin: isRoot ? form.is_admin : false,
        root_admin: isRoot ? form.root_admin : false,
        server_limit: Number(form.server_limit) || 0,
        memory_limit_mb: optionalNumber(form.memory_limit_mb),
        disk_limit_mb: optionalNumber(form.disk_limit_mb),
        cpu_limit: optionalNumber(form.cpu_limit),
      }),
    onSuccess: () => {
      toast.success("User created");
      setCreateOpen(false);
      setForm(emptyForm);
      invalidate();
    },
    onError: (error) => toast.error(error instanceof ApiError ? error.message : "Unable to create user"),
  });

  const updateUser = useMutation({
    mutationFn: (user: User) => {
      const payload: Record<string, unknown> = {
        username: form.username.trim(),
        email: form.email.trim(),
        name_first: form.name_first.trim(),
        name_last: form.name_last.trim(),
        suspended: form.suspended,
        server_limit: Number(form.server_limit) || 0,
        memory_limit_mb: optionalNumber(form.memory_limit_mb) ?? 0,
        disk_limit_mb: optionalNumber(form.disk_limit_mb) ?? 0,
        cpu_limit: optionalNumber(form.cpu_limit) ?? 0,
      };
      if (isRoot) {
        payload.is_admin = form.is_admin;
        payload.root_admin = form.root_admin;
      }
      if (form.password.trim()) payload.password = form.password;
      return api.admin.updateUser(user.id, payload);
    },
    onSuccess: () => {
      toast.success("User updated");
      setEditing(null);
      invalidate();
    },
    onError: (error) => toast.error(error instanceof ApiError ? error.message : "Unable to update user"),
  });

  const revokeSessions = useMutation({
    mutationFn: (id: string) => systemApi.revokeSessions(id),
    onSuccess: (result) => {
      toast.success(
        `Revoked ${result.data.revoked} ${result.data.revoked === 1 ? "session" : "sessions"}`,
      );
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Unable to revoke sessions"),
  });

  const deleteUser = useMutation({
    mutationFn: (id: string) => api.admin.deleteUser(id),
    onSuccess: () => {
      toast.success("User deleted");
      invalidate();
    },
    onError: (error) => toast.error(error instanceof ApiError ? error.message : "Unable to delete user"),
  });

  const bulkUsers = useMutation({
    mutationFn: ({ action, ids }: { action: BulkUserAction; ids: string[] }) =>
      bulkUserAction(action, ids),
    onSuccess: (result) => {
      const { action, results, succeeded, failed } = result.data;
      const past =
        action === "suspend"
          ? "suspended"
          : action === "unsuspend"
            ? "unsuspended"
            : action === "revoke_sessions"
              ? "signed out"
              : "deleted";
      if (succeeded > 0) {
        toast.success(`${succeeded} user${succeeded === 1 ? "" : "s"} ${past}`);
      }
      if (failed > 0) {
        const details = results
          .filter((entry) => !entry.ok)
          .slice(0, 3)
          .map((entry) => `${entry.username ?? entry.id}: ${entry.error}`)
          .join(" · ");
        toast.error(`${failed} user${failed === 1 ? "" : "s"} could not be ${past}`, {
          description: details,
        });
      }
      setSelected([]);
      invalidate();
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Bulk action failed"),
  });

  const submitting = createUser.isPending || updateUser.isPending;
  const list = users.data?.data ?? [];
  const meta = users.data?.meta;
  const selectable = list.filter(
    (user) => user.id !== currentUser?.id && (isRoot || !user.root_admin),
  );
  const allSelected =
    selectable.length > 0 && selectable.every((user) => selected.includes(user.id));
  const someSelected = selectable.some((user) => selected.includes(user.id));

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Users"
        description="Panel accounts, role assignments and per-account resource limits."
        actions={
          <Button
            size="sm"
            onClick={() => {
              setForm(emptyForm);
              setCreateOpen(true);
            }}
          >
            <Plus className="h-3.5 w-3.5" /> Create user
          </Button>
        }
      />

      <Card>
        <div className="flex flex-col gap-2 border-b border-neutral-900 p-3 sm:flex-row sm:items-center sm:justify-between">
          <SearchField
            value={search}
            onChange={(value) => {
              setSearch(value);
              setPage(1);
            }}
            placeholder="Search username or email…"
            className="w-full sm:max-w-xs"
          />
          <div className="flex items-center gap-2 text-[10px] text-neutral-600">
            <ShieldCheck className="h-3 w-3" />
            {isRoot ? "Root administrators can assign roles" : "Only root administrators can assign roles"}
          </div>
        </div>

        {selected.length > 0 ? (
          <div className="flex flex-wrap items-center gap-2 border-b border-neutral-900 bg-neutral-950/60 px-3 py-2">
            <span className="mr-1 text-[11px] text-neutral-400">
              {selected.length} selected
            </span>
            <ConfirmDialog
              title="Suspend selected users"
              description={`Suspend ${selected.length} selected user${selected.length === 1 ? "" : "s"}? Active sessions are signed out and sign-in is blocked until unsuspended.`}
              confirmLabel="Suspend"
              destructive
              pending={bulkUsers.isPending}
              onConfirm={() => bulkUsers.mutate({ action: "suspend", ids: selected })}
              trigger={
                <Button variant="secondary" size="sm" className="h-7 px-2 text-[10.5px]" disabled={bulkUsers.isPending}>
                  <Lock className="h-3 w-3" />
                  Suspend
                </Button>
              }
            />
            <Button
              variant="secondary"
              size="sm"
              className="h-7 px-2 text-[10.5px]"
              disabled={bulkUsers.isPending}
              onClick={() => bulkUsers.mutate({ action: "unsuspend", ids: selected })}
            >
              <LockOpen className="h-3 w-3" />
              Unsuspend
            </Button>
            <ConfirmDialog
              title="Revoke selected sessions"
              description={`Sign ${selected.length} selected user${selected.length === 1 ? "" : "s"} out of every browser and device? API keys keep working.`}
              confirmLabel="Revoke sessions"
              destructive={false}
              pending={bulkUsers.isPending}
              onConfirm={() => bulkUsers.mutate({ action: "revoke_sessions", ids: selected })}
              trigger={
                <Button variant="secondary" size="sm" className="h-7 px-2 text-[10.5px]" disabled={bulkUsers.isPending}>
                  <LogOut className="h-3 w-3" />
                  Revoke sessions
                </Button>
              }
            />
            <ConfirmDialog
              title="Delete selected users"
              description={`Delete ${selected.length} selected user${selected.length === 1 ? "" : "s"}? Accounts that still own servers are skipped. This cannot be undone.`}
              confirmLabel="Delete users"
              destructive
              pending={bulkUsers.isPending}
              onConfirm={() => bulkUsers.mutate({ action: "delete", ids: selected })}
              trigger={
                <Button variant="destructive-outline" size="sm" className="h-7 px-2 text-[10.5px]" disabled={bulkUsers.isPending}>
                  <Trash2 className="h-3 w-3" />
                  Delete
                </Button>
              }
            />
            <Button
              variant="ghost"
              size="sm"
              className="h-7 px-2 text-[10.5px] text-neutral-500"
              onClick={() => setSelected([])}
            >
              Clear
            </Button>
          </div>
        ) : null}

        {users.isLoading ? (
          <LoadingTable rows={6} columns={6} />
        ) : users.error ? (
          <div className="p-3">
            <ErrorNotice
              message={users.error instanceof Error ? users.error.message : "Unable to load users"}
            />
          </div>
        ) : list.length === 0 ? (
          <EmptyState
            icon={<UsersIcon className="h-7 w-7" />}
            title="No users found"
            description={search ? "No account matches this search." : "Create the first panel account."}
          />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead className="w-8 pr-0">
                  <Checkbox
                    checked={allSelected ? true : someSelected ? "indeterminate" : false}
                    disabled={selectable.length === 0}
                    onCheckedChange={(checked) =>
                      setSelected(checked ? selectable.map((user) => user.id) : [])
                    }
                    aria-label="Select all users on this page"
                  />
                </TableHead>
                <TableHead>User</TableHead>
                <TableHead>Role</TableHead>
                <TableHead>Servers</TableHead>
                <TableHead>Limits</TableHead>
                <TableHead>Created</TableHead>
                <TableHead className="text-right">Actions</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((user) => {
                const locked =
                  user.id === currentUser?.id || (!isRoot && user.root_admin);
                return (
                <TableRow key={user.id}>
                  <TableCell className="w-8 pr-0">
                    <Checkbox
                      checked={selected.includes(user.id)}
                      disabled={locked}
                      onCheckedChange={(checked) =>
                        setSelected((current) =>
                          checked
                            ? Array.from(new Set([...current, user.id]))
                            : current.filter((id) => id !== user.id),
                        )
                      }
                      aria-label={`Select ${user.username}`}
                    />
                  </TableCell>
                  <TableCell>
                    <div className="flex items-center gap-2">
                      <span className="flex h-7 w-7 shrink-0 items-center justify-center rounded-full bg-neutral-800 text-[10px] font-medium text-neutral-200">
                        {(user.username[0] ?? "?").toUpperCase()}
                      </span>
                      <div className="min-w-0">
                        <div className="truncate text-[12.5px] text-neutral-100">{user.username}</div>
                        <div className="truncate text-[10.5px] text-neutral-600">{user.email}</div>
                      </div>
                    </div>
                  </TableCell>
                  <TableCell>
                    <div className="flex flex-wrap gap-1">
                      {user.root_admin ? (
                        <Badge variant="info">Root</Badge>
                      ) : user.is_admin ? (
                        <Badge variant="warning">Admin</Badge>
                      ) : (
                        <Badge variant="outline">Client</Badge>
                      )}
                      {user.suspended ? <Badge variant="danger">Suspended</Badge> : null}
                    </div>
                  </TableCell>
                  <TableCell>
                    <Link
                      to={`/admin/servers?owner=${user.id}`}
                      className="tabular text-[12px] text-neutral-400 hover:text-neutral-50 hover:underline"
                    >
                      {user.server_count ?? 0} / {user.server_limit}
                    </Link>
                  </TableCell>
                  <TableCell>
                    <div className="text-[10.5px] leading-relaxed text-neutral-500">
                      <div>{formatMegabytes(user.memory_limit_mb)} memory</div>
                      <div>{formatMegabytes(user.disk_limit_mb)} disk</div>
                      <div>{user.cpu_limit === null ? "No CPU cap" : `${user.cpu_limit}% CPU`}</div>
                    </div>
                  </TableCell>
                  <TableCell>
                    <div className="text-[11px] text-neutral-400">{formatRelative(user.created_at)}</div>
                    <div className="text-[10px] text-neutral-700">{formatDateTime(user.created_at)}</div>
                  </TableCell>
                  <TableCell>
                    <div className="flex items-center justify-end gap-1">
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label={`Edit ${user.username}`}
                        onClick={() => {
                          setForm(fromUser(user));
                          setEditing(user);
                        }}
                      >
                        <Pencil className="h-3.5 w-3.5" />
                      </Button>
                      {isRoot && user.id !== currentUser?.id ? (
                        <ConfirmDialog
                          title="Revoke sessions"
                          description={`Sign ${user.username} out of every browser and device? API keys keep working.`}
                          confirmLabel="Revoke sessions"
                          destructive={false}
                          pending={revokeSessions.isPending}
                          onConfirm={() => revokeSessions.mutate(user.id)}
                          trigger={
                            <Button
                              variant="ghost"
                              size="icon-sm"
                              aria-label={`Revoke sessions for ${user.username}`}
                            >
                              <LogOut className="h-3.5 w-3.5" />
                            </Button>
                          }
                        />
                      ) : null}
                      {user.id === currentUser?.id ? (
                        <span className="px-1 text-[10px] text-neutral-700">You</span>
                      ) : (
                        <ConfirmDialog
                          title="Delete user"
                          description={`Delete ${user.username}? This cannot be undone and is blocked while the account still owns servers.`}
                          confirmLabel="Delete user"
                          pending={deleteUser.isPending}
                          onConfirm={() => deleteUser.mutate(user.id)}
                          trigger={
                            <Button
                              variant="ghost"
                              size="icon-sm"
                              aria-label={`Delete ${user.username}`}
                            >
                              <Trash2 className="h-3.5 w-3.5 text-red-400" />
                            </Button>
                          }
                        />
                      )}
                    </div>
                  </TableCell>
                </TableRow>
                );
              })}
            </TableBody>
          </Table>
        )}

        {meta ? (
          <Pagination page={meta.page} pages={meta.pages} total={meta.total} onPage={setPage} />
        ) : null}
      </Card>

      <Dialog
        open={createOpen}
        onOpenChange={(open) => {
          setCreateOpen(open);
          if (!open) setForm(emptyForm);
        }}
      >
        <DialogContent className="max-h-[90vh] max-w-xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle>Create user</DialogTitle>
            <DialogDescription>
              Accounts are limited by their server slots and optional resource caps.
            </DialogDescription>
          </DialogHeader>
          <UserFields form={form} setForm={setForm} isRoot={isRoot} requirePassword />
          {createUser.error ? (
            <ErrorNotice
              message={createUser.error instanceof ApiError ? createUser.error.message : "Create failed"}
            />
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setCreateOpen(false)}>
              Cancel
            </Button>
            <Button
              disabled={submitting || !form.username.trim() || !form.email.trim() || !form.password}
              onClick={() => createUser.mutate()}
            >
              {createUser.isPending ? <Spinner className="border-primary-foreground/30 border-t-primary-foreground" /> : null}
              Create user
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={editing !== null}
        onOpenChange={(open) => {
          if (!open) setEditing(null);
        }}
      >
        <DialogContent className="max-h-[90vh] max-w-xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle>Edit {editing?.username}</DialogTitle>
            <DialogDescription>
              Leave the password blank to keep the current one. Clearing a limit removes it.
            </DialogDescription>
          </DialogHeader>
          <UserFields form={form} setForm={setForm} isRoot={isRoot} requirePassword={false} />
          {updateUser.error ? (
            <ErrorNotice
              message={updateUser.error instanceof ApiError ? updateUser.error.message : "Update failed"}
            />
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setEditing(null)}>
              Cancel
            </Button>
            <Button
              disabled={submitting}
              onClick={() => {
                if (editing) updateUser.mutate(editing);
              }}
            >
              {updateUser.isPending ? <Spinner className="border-primary-foreground/30 border-t-primary-foreground" /> : null}
              Save changes
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function UserFields({
  form,
  setForm,
  isRoot,
  requirePassword,
}: {
  form: UserFormState;
  setForm: (form: UserFormState) => void;
  isRoot: boolean;
  requirePassword: boolean;
}) {
  return (
    <div className="space-y-3.5">
      <div className="grid gap-3 sm:grid-cols-2">
        <div className="space-y-1.5">
          <Label htmlFor="username">Username</Label>
          <Input
            id="username"
            value={form.username}
            onChange={(event) => setForm({ ...form, username: event.target.value })}
            placeholder="player"
          />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="email">Email</Label>
          <Input
            id="email"
            type="email"
            value={form.email}
            onChange={(event) => setForm({ ...form, email: event.target.value })}
            placeholder="player@example.com"
          />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="first">First name</Label>
          <Input
            id="first"
            value={form.name_first}
            onChange={(event) => setForm({ ...form, name_first: event.target.value })}
          />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="last">Last name</Label>
          <Input
            id="last"
            value={form.name_last}
            onChange={(event) => setForm({ ...form, name_last: event.target.value })}
          />
        </div>
      </div>

      <div className="space-y-1.5">
        <Label htmlFor="password">
          {requirePassword ? "Password" : "New password (optional)"}
        </Label>
        <Input
          id="password"
          type="password"
          autoComplete="new-password"
          value={form.password}
          onChange={(event) => setForm({ ...form, password: event.target.value })}
          placeholder={requirePassword ? "At least 8 characters" : "Leave blank to keep current"}
        />
      </div>

      <div className="grid gap-3 sm:grid-cols-2">
        <div className="space-y-1.5">
          <Label htmlFor="server-limit">Server slots</Label>
          <Input
            id="server-limit"
            type="number"
            min={0}
            value={form.server_limit}
            onChange={(event) => setForm({ ...form, server_limit: event.target.value })}
          />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="cpu-limit">CPU limit (%)</Label>
          <Input
            id="cpu-limit"
            type="number"
            min={0}
            placeholder="Unlimited"
            value={form.cpu_limit}
            onChange={(event) => setForm({ ...form, cpu_limit: event.target.value })}
          />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="memory-limit">Memory limit (MB)</Label>
          <Input
            id="memory-limit"
            type="number"
            min={0}
            placeholder="Unlimited"
            value={form.memory_limit_mb}
            onChange={(event) => setForm({ ...form, memory_limit_mb: event.target.value })}
          />
        </div>
        <div className="space-y-1.5">
          <Label htmlFor="disk-limit">Disk limit (MB)</Label>
          <Input
            id="disk-limit"
            type="number"
            min={0}
            placeholder="Unlimited"
            value={form.disk_limit_mb}
            onChange={(event) => setForm({ ...form, disk_limit_mb: event.target.value })}
          />
        </div>
      </div>

      <div className="flex flex-wrap gap-x-6 gap-y-2 rounded border border-neutral-900 p-3">
        {isRoot ? (
          <>
            <label className="flex items-center gap-2 text-[12px] text-neutral-300">
              <input
                type="checkbox"
                className="h-3.5 w-3.5 accent-white"
                checked={form.is_admin}
                onChange={(event) => setForm({ ...form, is_admin: event.target.checked })}
              />
              Administrator
            </label>
            <label className="flex items-center gap-2 text-[12px] text-neutral-300">
              <input
                type="checkbox"
                className="h-3.5 w-3.5 accent-white"
                checked={form.root_admin}
                onChange={(event) =>
                  setForm({
                    ...form,
                    root_admin: event.target.checked,
                    is_admin: event.target.checked ? true : form.is_admin,
                  })
                }
              />
              Root administrator
            </label>
          </>
        ) : null}
        <label className="flex items-center gap-2 text-[12px] text-neutral-300">
          <input
            type="checkbox"
            className="h-3.5 w-3.5 accent-white"
            checked={form.suspended}
            onChange={(event) => setForm({ ...form, suspended: event.target.checked })}
          />
          Suspended
        </label>
      </div>
    </div>
  );
}
