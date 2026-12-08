import { useState } from "react";
import { Link, useNavigate } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { LogIn, LogOut, Pencil, Plus, Server as ServerIcon, ShieldCheck, Trash2, Users as UsersIcon } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { ME_QUERY_KEY } from "@/lib/auth";
import { systemApi } from "@/lib/features/system";
import { formatDateTime, formatMegabytes, formatRelative } from "@/lib/utils";
import type { User } from "@/lib/types";
import { useAuthStore } from "@/stores/auth";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Card } from "@/components/ui/card";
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
  StatusBadge,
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

  const navigate = useNavigate();
  const setSession = useAuthStore((state) => state.setSession);
  const [serversFor, setServersFor] = useState<User | null>(null);

  const userServers = useQuery({
    queryKey: ["admin-user-servers", serversFor?.id],
    queryFn: async () => (await api.admin.userServers(serversFor?.id ?? "")).data,
    enabled: Boolean(serversFor),
  });

  const impersonate = useMutation({
    mutationFn: (user: User) => api.admin.impersonate(user.id),
    onSuccess: async (_result, user) => {
      const me = await queryClient.fetchQuery({
        queryKey: ME_QUERY_KEY,
        queryFn: async () => (await api.auth.me()).data,
      });
      setSession(me);
      queryClient.removeQueries({ queryKey: ["admin-users"] });
      toast.success(
        `You are now signed in as ${user.username}. Sign out and back in to return to your admin account.`,
      );
      navigate("/", { replace: true });
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Unable to impersonate user"),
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

  const submitting = createUser.isPending || updateUser.isPending;
  const list = users.data?.data ?? [];
  const meta = users.data?.meta;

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

        {users.isLoading ? (
          <LoadingTable rows={6} columns={5} />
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
                <TableHead>User</TableHead>
                <TableHead>Role</TableHead>
                <TableHead>Servers</TableHead>
                <TableHead>Limits</TableHead>
                <TableHead>Created</TableHead>
                <TableHead className="text-right">Actions</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((user) => (
                <TableRow key={user.id}>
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
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label={`View servers owned by ${user.username}`}
                        title="View servers"
                        onClick={() => setServersFor(user)}
                      >
                        <ServerIcon className="h-3.5 w-3.5" />
                      </Button>
                      {user.id !== currentUser?.id ? (
                        <ConfirmDialog
                          title={`Sign in as ${user.username}?`}
                          description="Your browser session switches to this account so you can see exactly what they see. The switch is recorded in the audit log. Sign out and back in with your own credentials to return."
                          confirmLabel="Sign in as user"
                          destructive={false}
                          pending={impersonate.isPending}
                          onConfirm={() => impersonate.mutate(user)}
                          trigger={
                            <Button
                              variant="ghost"
                              size="icon-sm"
                              aria-label={`Impersonate ${user.username}`}
                              title="Impersonate"
                            >
                              <LogIn className="h-3.5 w-3.5" />
                            </Button>
                          }
                        />
                      ) : null}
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
              ))}
            </TableBody>
          </Table>
        )}

        {meta ? (
          <Pagination page={meta.page} pages={meta.pages} total={meta.total} onPage={setPage} />
        ) : null}
      </Card>

      <Dialog
        open={serversFor !== null}
        onOpenChange={(open) => {
          if (!open) setServersFor(null);
        }}
      >
        <DialogContent className="max-w-2xl">
          <DialogHeader>
            <DialogTitle>Servers owned by {serversFor?.username}</DialogTitle>
            <DialogDescription>
              Every server this account owns, across all nodes.
            </DialogDescription>
          </DialogHeader>
          {userServers.isLoading ? (
            <LoadingTable rows={3} columns={3} />
          ) : userServers.isError ? (
            <ErrorNotice
              message={
                userServers.error instanceof ApiError
                  ? userServers.error.message
                  : "Unable to load servers"
              }
            />
          ) : (userServers.data ?? []).length === 0 ? (
            <p className="py-4 text-center text-xs text-neutral-600">
              This account does not own any servers.
            </p>
          ) : (
            <div className="max-h-[50vh] divide-y divide-neutral-900 overflow-y-auto">
              {(userServers.data ?? []).map((server) => (
                <div key={server.uuid} className="flex items-center justify-between gap-3 py-2.5">
                  <div className="min-w-0">
                    <Link
                      to={`/servers/${server.uuid}`}
                      className="block truncate text-[12.5px] font-medium text-neutral-100 hover:underline"
                      onClick={() => setServersFor(null)}
                    >
                      {server.name}
                    </Link>
                    <div className="text-[10.5px] text-neutral-600">
                      {server.node} · {server.egg} · {formatMegabytes(server.memory_mb)} memory ·{" "}
                      {formatMegabytes(server.disk_mb)} disk
                    </div>
                  </div>
                  <StatusBadge status={server.suspended ? "suspended" : server.status} />
                </div>
              ))}
            </div>
          )}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setServersFor(null)}>
              Close
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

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
