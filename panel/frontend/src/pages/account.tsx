import { useEffect, useState } from "react";
import { useNavigate } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Check, Download, KeyRound, Laptop, Palette, Plus, RotateCcw, Trash2, TriangleAlert } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { formatDateTime, formatMegabytes, formatRelative } from "@/lib/utils";
import { ACCENT_SWATCHES, THEME_PRESETS, presetPreview } from "@/lib/themes";
import { useThemeStore } from "@/stores/theme";
import { useAuthStore } from "@/stores/auth";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Badge } from "@/components/ui/badge";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  ErrorNotice,
  ConfirmDialog,
  CopyButton,
  LoadingTable,
  PageHeader,
  Stat,
} from "@/components/common";

function errorMessage(error: unknown): string | null {
  return error instanceof ApiError ? error.message : null;
}

function AppearanceCard() {
  const preset = useThemeStore((state) => state.preset);
  const accent = useThemeStore((state) => state.accent);
  const setPreset = useThemeStore((state) => state.setPreset);
  const setAccent = useThemeStore((state) => state.setAccent);
  const reset = useThemeStore((state) => state.reset);

  return (
    <Card>
      <CardHeader className="flex-row items-start justify-between gap-3">
        <div>
          <CardTitle className="flex items-center gap-2">
            <Palette className="h-3.5 w-3.5 text-neutral-500" /> Appearance
          </CardTitle>
          <CardDescription>
            Pick a surface palette and accent. Changes apply immediately and stay in this browser.
          </CardDescription>
        </div>
        <Badge variant="outline">Local</Badge>
      </CardHeader>
      <CardContent className="space-y-5">
        <div>
          <Label>Theme</Label>
          <div className="mt-2 grid gap-2 sm:grid-cols-2 lg:grid-cols-3">
            {THEME_PRESETS.map((theme) => {
              const preview = presetPreview(theme);
              const selected = theme.id === preset;
              return (
                <button
                  key={theme.id}
                  type="button"
                  aria-pressed={selected}
                  onClick={() => setPreset(theme.id)}
                  className={`rounded-md border p-2.5 text-left transition-colors ${
                    selected
                      ? "border-primary bg-neutral-900/60"
                      : "border-neutral-800 bg-neutral-950/40 hover:border-neutral-700"
                  }`}
                >
                  <div
                    className="relative h-12 overflow-hidden rounded border"
                    style={{ background: preview.background, borderColor: preview.border }}
                  >
                    <div
                      className="absolute inset-y-0 left-0 w-8 border-r"
                      style={{ background: preview.card, borderColor: preview.border }}
                    />
                    <div
                      className="absolute left-11 top-3 h-1.5 w-14 rounded-full"
                      style={{ background: preview.text, opacity: 0.8 }}
                    />
                    <div
                      className="absolute left-11 top-6 h-1 w-9 rounded-full"
                      style={{ background: preview.text, opacity: 0.35 }}
                    />
                    <div
                      className="absolute bottom-2.5 right-2.5 h-3 w-3 rounded-full"
                      style={{ background: selected ? accent : theme.accent }}
                    />
                  </div>
                  <div className="mt-2 flex items-center justify-between gap-2">
                    <span className="text-[11.5px] font-medium text-neutral-200">{theme.name}</span>
                    {selected ? <Check className="h-3 w-3 text-primary" /> : null}
                  </div>
                  <div className="mt-0.5 text-[10px] text-neutral-600">{theme.description}</div>
                </button>
              );
            })}
          </div>
        </div>

        <div>
          <Label>Accent</Label>
          <div className="mt-2 flex flex-wrap items-center gap-2">
            {ACCENT_SWATCHES.map((swatch) => (
              <button
                key={swatch.value}
                type="button"
                aria-label={swatch.name}
                aria-pressed={accent === swatch.value}
                onClick={() => setAccent(swatch.value)}
                className={`flex h-7 w-7 items-center justify-center rounded-full border-2 transition-transform hover:scale-105 ${
                  accent === swatch.value ? "border-neutral-100" : "border-transparent"
                }`}
                style={{ background: swatch.value }}
              >
                {accent === swatch.value ? (
                  <Check className="h-3 w-3 text-primary-foreground" strokeWidth={3} />
                ) : null}
              </button>
            ))}
            <label className="ml-1 inline-flex h-7 cursor-pointer items-center gap-2 rounded border border-neutral-800 px-2 text-[10.5px] text-neutral-500 transition-colors hover:border-neutral-700 hover:text-neutral-300">
              <input
                type="color"
                value={accent}
                onChange={(event) => setAccent(event.target.value)}
                className="h-4 w-4 cursor-pointer rounded-full border-0 bg-transparent p-0"
                aria-label="Custom accent color"
              />
              Custom
            </label>
            <span className="font-mono text-[10px] text-neutral-600">{accent}</span>
          </div>
        </div>

        <div className="flex items-center justify-between gap-3 border-t border-neutral-900 pt-3">
          <p className="text-[10px] text-neutral-600">
            Theme preference is stored on this device. Server data and account settings are unaffected.
          </p>
          <Button
            variant="ghost"
            size="sm"
            disabled={preset === THEME_PRESETS[0].id && accent === THEME_PRESETS[0].accent}
            onClick={reset}
          >
            <RotateCcw className="h-3 w-3" /> Reset
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}

export default function AccountPage() {
  const queryClient = useQueryClient();
  const account = useQuery({
    queryKey: ["account"],
    queryFn: async () => (await api.client.account()).data,
  });
  const sessions = useQuery({
    queryKey: ["sessions"],
    queryFn: async () => (await api.auth.sessions()).data,
  });
  const keys = useQuery({
    queryKey: ["api-keys"],
    queryFn: async () => (await api.client.apiKeys()).data,
  });

  const [profile, setProfile] = useState({ name_first: "", name_last: "", email: "" });
  const [passwords, setPasswords] = useState({ current: "", next: "", confirm: "" });
  const [keyName, setKeyName] = useState("");
  const [keyIps, setKeyIps] = useState("");
  const [keyDialog, setKeyDialog] = useState(false);
  const [token, setToken] = useState<string | null>(null);
  const [deletePassword, setDeletePassword] = useState("");
  const navigate = useNavigate();
  const clearSession = useAuthStore((state) => state.clear);

  useEffect(() => {
    if (account.data) {
      setProfile({
        name_first: account.data.user.name_first,
        name_last: account.data.user.name_last,
        email: account.data.user.email,
      });
    }
  }, [account.data]);

  const updateProfile = useMutation({
    mutationFn: () => api.client.updateAccount(profile),
    onSuccess: () => {
      toast.success("Profile updated");
      void queryClient.invalidateQueries({ queryKey: ["account"] });
      void queryClient.invalidateQueries({ queryKey: ["me"] });
    },
    onError: (error) => toast.error(errorMessage(error) ?? "Unable to update profile"),
  });

  const updatePassword = useMutation({
    mutationFn: () => api.auth.password({ current_password: passwords.current, new_password: passwords.next }),
    onSuccess: () => {
      toast.success("Password changed");
      setPasswords({ current: "", next: "", confirm: "" });
    },
    onError: (error) => toast.error(errorMessage(error) ?? "Unable to change password"),
  });

  const revoke = useMutation({
    mutationFn: (id: string) => api.auth.revokeSession(id),
    onSuccess: () => {
      toast.success("Session revoked");
      void queryClient.invalidateQueries({ queryKey: ["sessions"] });
    },
    onError: (error) => toast.error(errorMessage(error) ?? "Unable to revoke session"),
  });

  const createKey = useMutation({
    mutationFn: () =>
      api.client.createApiKey({
        name: keyName,
        allowed_ips: keyIps
          .split(/[\s,]+/)
          .map((entry) => entry.trim())
          .filter(Boolean),
      }),
    onSuccess: (result) => {
      setToken(result.data.token);
      setKeyName("");
      setKeyIps("");
      setKeyDialog(false);
      void queryClient.invalidateQueries({ queryKey: ["api-keys"] });
    },
    onError: (error) => toast.error(errorMessage(error) ?? "Unable to create API key"),
  });

  const deleteAccount = useMutation({
    mutationFn: () => api.client.deleteAccount(deletePassword),
    onSuccess: () => {
      clearSession();
      queryClient.clear();
      toast.success("Your account has been deleted");
      navigate("/login", { replace: true });
    },
    onError: (error) => toast.error(errorMessage(error) ?? "Unable to delete account"),
  });

  const deleteKey = useMutation({
    mutationFn: (id: string) => api.client.deleteApiKey(id),
    onSuccess: () => {
      toast.success("API key deleted");
      void queryClient.invalidateQueries({ queryKey: ["api-keys"] });
    },
    onError: (error) => toast.error(errorMessage(error) ?? "Unable to delete API key"),
  });

  const usage = account.data?.usage;
  const limits = account.data?.limits;
  const passwordMismatch = passwords.next.length > 0 && passwords.next !== passwords.confirm;

  return (
    <div className="space-y-8">
      <PageHeader
        eyebrow="Account"
        title="Account settings"
        description="Manage your identity, appearance, credentials, sessions and API access."
      />

      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Stat label="Servers" value={usage?.servers ?? 0} hint={`Limit ${limits?.servers ?? 0}`} />
        <Stat label="Memory" value={formatMegabytes(limits?.memory_mb ?? null)} hint="Account limit" />
        <Stat label="Disk" value={formatMegabytes(limits?.disk_mb ?? null)} hint="Account limit" />
        <Stat label="API keys" value={usage?.api_keys ?? 0} hint="Active keys" />
      </div>

      <div className="grid gap-4 lg:grid-cols-2">
        <Card>
          <CardHeader>
            <CardTitle>Profile</CardTitle>
            <CardDescription>Your display name and sign-in email.</CardDescription>
          </CardHeader>
          <CardContent>
            <form
              className="space-y-3.5"
              onSubmit={(event) => {
                event.preventDefault();
                updateProfile.mutate();
              }}
            >
              {updateProfile.error ? <ErrorNotice message={errorMessage(updateProfile.error) ?? "Update failed"} /> : null}
              <div className="grid grid-cols-2 gap-3">
                <div className="space-y-1.5">
                  <Label htmlFor="first">First name</Label>
                  <Input
                    id="first"
                    value={profile.name_first}
                    onChange={(event) => setProfile({ ...profile, name_first: event.target.value })}
                  />
                </div>
                <div className="space-y-1.5">
                  <Label htmlFor="last">Last name</Label>
                  <Input
                    id="last"
                    value={profile.name_last}
                    onChange={(event) => setProfile({ ...profile, name_last: event.target.value })}
                  />
                </div>
              </div>
              <div className="space-y-1.5">
                <Label htmlFor="email">Email</Label>
                <Input
                  id="email"
                  type="email"
                  value={profile.email}
                  onChange={(event) => setProfile({ ...profile, email: event.target.value })}
                />
              </div>
              <div className="flex items-center justify-between pt-1">
                <span className="text-[10px] text-neutral-600">
                  Member since {formatDateTime(account.data?.user.created_at)}
                </span>
                <Button type="submit" size="sm" disabled={updateProfile.isPending}>
                  Save profile
                </Button>
              </div>
            </form>
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>Password</CardTitle>
            <CardDescription>Changing your password signs out other sessions.</CardDescription>
          </CardHeader>
          <CardContent>
            <form
              className="space-y-3.5"
              onSubmit={(event) => {
                event.preventDefault();
                if (passwordMismatch) return;
                updatePassword.mutate();
              }}
            >
              {updatePassword.error ? <ErrorNotice message={errorMessage(updatePassword.error) ?? "Change failed"} /> : null}
              <div className="space-y-1.5">
                <Label htmlFor="current">Current password</Label>
                <Input
                  id="current"
                  type="password"
                  autoComplete="current-password"
                  value={passwords.current}
                  onChange={(event) => setPasswords({ ...passwords, current: event.target.value })}
                  required
                />
              </div>
              <div className="grid grid-cols-2 gap-3">
                <div className="space-y-1.5">
                  <Label htmlFor="next">New password</Label>
                  <Input
                    id="next"
                    type="password"
                    autoComplete="new-password"
                    value={passwords.next}
                    onChange={(event) => setPasswords({ ...passwords, next: event.target.value })}
                    required
                  />
                </div>
                <div className="space-y-1.5">
                  <Label htmlFor="confirm">Confirm</Label>
                  <Input
                    id="confirm"
                    type="password"
                    autoComplete="new-password"
                    value={passwords.confirm}
                    onChange={(event) => setPasswords({ ...passwords, confirm: event.target.value })}
                    required
                  />
                </div>
              </div>
              {passwordMismatch ? <p className="text-[11px] text-red-400">Passwords do not match.</p> : null}
              <div className="flex justify-end pt-1">
                <Button type="submit" size="sm" disabled={updatePassword.isPending || passwordMismatch}>
                  Change password
                </Button>
              </div>
            </form>
          </CardContent>
        </Card>
      </div>

      <AppearanceCard />

      <Card>
        <CardHeader className="flex-row items-center justify-between">
          <div>
            <CardTitle>Sessions</CardTitle>
            <CardDescription>Devices currently signed in to this account.</CardDescription>
          </div>
          <Badge variant="outline">{sessions.data?.length ?? 0} active</Badge>
        </CardHeader>
        <CardContent className="space-y-2">
          {sessions.isLoading ? (
            <LoadingTable rows={2} columns={3} />
          ) : (
            sessions.data?.map((session) => (
              <div
                key={session.id}
                className="flex items-center justify-between gap-3 rounded border border-neutral-900 px-3 py-2.5"
              >
                <div className="flex min-w-0 items-center gap-2.5">
                  <Laptop className="h-3.5 w-3.5 shrink-0 text-neutral-600" />
                  <div className="min-w-0">
                    <div className="flex items-center gap-2 text-[12px] text-neutral-200">
                      <span className="truncate">{session.ip || "Unknown address"}</span>
                      {session.current ? <Badge variant="success">This device</Badge> : null}
                    </div>
                    <div className="truncate text-[10.5px] text-neutral-600">
                      {session.user_agent || "Unknown client"} · expires {formatRelative(session.expires_at)}
                    </div>
                  </div>
                </div>
                {session.current ? (
                  <span className="text-[10px] text-neutral-700">Current</span>
                ) : (
                  <ConfirmDialog
                    title="Revoke session"
                    description="This device will be signed out immediately."
                    confirmLabel="Revoke"
                    pending={revoke.isPending}
                    onConfirm={() => revoke.mutate(session.id)}
                    trigger={
                      <Button variant="ghost" size="sm">
                        Revoke
                      </Button>
                    }
                  />
                )}
              </div>
            ))
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader className="flex-row items-center justify-between">
          <div>
            <CardTitle>API keys</CardTitle>
            <CardDescription>
              Scoped credentials for automation. Use the identifier and secret as a bearer token.
            </CardDescription>
          </div>
          <Button size="sm" variant="secondary" onClick={() => setKeyDialog(true)}>
            <Plus className="h-3.5 w-3.5" /> Create key
          </Button>
        </CardHeader>
        <CardContent className="space-y-2">
          {keys.isLoading ? (
            <LoadingTable rows={2} columns={3} />
          ) : keys.data && keys.data.length > 0 ? (
            keys.data.map((key) => (
              <div
                key={key.id}
                className="flex items-center justify-between gap-3 rounded border border-neutral-900 px-3 py-2.5"
              >
                <div className="flex min-w-0 items-center gap-2.5">
                  <KeyRound className="h-3.5 w-3.5 shrink-0 text-neutral-600" />
                  <div className="min-w-0">
                    <div className="truncate text-[12px] text-neutral-200">{key.name}</div>
                    <div className="truncate font-mono text-[10.5px] text-neutral-600">
                      {key.identifier} · created {formatRelative(key.created_at)} · last used{" "}
                      {formatRelative(key.last_used_at)}
                    </div>
                    {key.allowed_ips.length > 0 ? (
                      <div className="mt-1 flex flex-wrap gap-1">
                        {key.allowed_ips.map((ip) => (
                          <span
                            key={ip}
                            className="rounded border border-neutral-800 bg-neutral-950 px-1.5 py-0.5 font-mono text-[9.5px] text-neutral-400"
                          >
                            {ip}
                          </span>
                        ))}
                      </div>
                    ) : null}
                  </div>
                </div>
                <ConfirmDialog
                  title="Delete API key"
                  description="Any automation using this key will stop working immediately."
                  confirmLabel="Delete key"
                  pending={deleteKey.isPending}
                  onConfirm={() => deleteKey.mutate(key.id)}
                  trigger={
                    <Button variant="ghost" size="icon-sm" aria-label="Delete API key">
                      <Trash2 className="h-3.5 w-3.5" />
                    </Button>
                  }
                />
              </div>
            ))
          ) : (
            <p className="py-4 text-center text-xs text-neutral-600">No API keys yet.</p>
          )}
        </CardContent>
      </Card>

      <Dialog open={keyDialog} onOpenChange={setKeyDialog}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Create API key</DialogTitle>
            <DialogDescription>
              Name the key after the integration that will use it. The secret is shown once.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-1.5">
            <Label htmlFor="key-name">Key name</Label>
            <Input
              id="key-name"
              placeholder="Deployment pipeline"
              value={keyName}
              onChange={(event) => setKeyName(event.target.value)}
            />
          </div>
          <div className="space-y-1.5">
            <Label htmlFor="key-ips">Allowed IP addresses (optional)</Label>
            <Input
              id="key-ips"
              placeholder="203.0.113.10, 2001:db8::1"
              value={keyIps}
              onChange={(event) => setKeyIps(event.target.value)}
            />
            <p className="text-[10.5px] leading-relaxed text-neutral-600">
              Comma or space separated. When set, the key is rejected from any other address —
              only use this when the panel can see your real client IP (direct connections or a
              trusted proxy).
            </p>
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setKeyDialog(false)}>
              Cancel
            </Button>
            <Button disabled={!keyName.trim() || createKey.isPending} onClick={() => createKey.mutate()}>
              Create key
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Card>
        <CardHeader>
          <CardTitle>Your data</CardTitle>
          <CardDescription>
            Download a JSON export of your account: profile, servers, API key metadata, sessions,
            recent activity and support tickets. Secrets and password hashes are never included.
          </CardDescription>
        </CardHeader>
        <CardContent>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => window.location.assign(api.client.accountExportUrl())}
          >
            <Download className="h-3.5 w-3.5" /> Download account export
          </Button>
        </CardContent>
      </Card>

      <Card className="border-red-900/50">
        <CardHeader>
          <CardTitle className="flex items-center gap-2 text-red-300">
            <TriangleAlert className="h-4 w-4" /> Danger zone
          </CardTitle>
          <CardDescription>
            Permanently delete your account. This is blocked while you still own servers — delete
            or transfer them first. Root administrator accounts cannot be deleted.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          <div className="max-w-sm space-y-1.5">
            <Label htmlFor="delete-password">Confirm with your password</Label>
            <Input
              id="delete-password"
              type="password"
              autoComplete="current-password"
              value={deletePassword}
              onChange={(event) => setDeletePassword(event.target.value)}
              placeholder="Current password"
            />
          </div>
          <ConfirmDialog
            title="Delete your account?"
            description="Your profile, sessions, API keys and preferences will be removed permanently. This cannot be undone."
            confirmLabel="Delete account"
            pending={deleteAccount.isPending}
            onConfirm={() => deleteAccount.mutate()}
            trigger={
              <Button variant="destructive-outline" size="sm" disabled={!deletePassword}>
                <Trash2 className="h-3.5 w-3.5" /> Delete my account
              </Button>
            }
          />
        </CardContent>
      </Card>

      <Dialog open={token !== null} onOpenChange={(open) => !open && setToken(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>API key created</DialogTitle>
            <DialogDescription>
              Copy the token now. Blooming stores only its hash and cannot show it again.
            </DialogDescription>
          </DialogHeader>
          <div className="flex items-center gap-2 rounded border border-neutral-800 bg-neutral-950/50 px-3 py-2">
            <code className="min-w-0 flex-1 break-all font-mono text-[11px] text-neutral-300">{token}</code>
          </div>
          <DialogFooter>
            <CopyButton value={token ?? ""} label="Copy token" />
            <Button variant="secondary" onClick={() => setToken(null)}>
              Done
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
