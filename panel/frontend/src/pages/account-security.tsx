import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Activity,
  BellRing,
  Check,
  Copy,
  Download,
  KeyRound,
  LifeBuoy,
  Lock,
  RefreshCw,
  ShieldCheck,
  ShieldOff,
  Smartphone,
} from "lucide-react";
import { toast } from "sonner";
import { ApiError } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/utils";
import {
  NOTIFICATION_PREFERENCE_LABELS,
  securityApi,
  type ActivityEntry,
  type NotificationPreferenceKey,
  type NotificationPreferences,
} from "@/lib/features/security";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Badge } from "@/components/ui/badge";
import { Switch } from "@/components/ui/switch";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  CopyButton,
  EmptyState,
  ErrorNotice,
  PageHeader,
  Pagination,
  Stat,
} from "@/components/common";

function message(error: unknown, fallback: string): string {
  return error instanceof ApiError ? error.message : fallback;
}

const PREFERENCE_ORDER: NotificationPreferenceKey[] = [
  "ticket_reply",
  "alert",
  "announcement",
  "backup",
  "install",
  "login",
];

function RecoveryCodes({ codes }: { codes: string[] }) {
  return (
    <div className="rounded border border-neutral-800 bg-neutral-950/60 p-3">
      <div className="mb-2 flex items-center justify-between gap-2">
        <span className="text-[10px] uppercase tracking-[0.1em] text-neutral-600">
          Recovery codes
        </span>
        <CopyButton value={codes.join("\n")} label="Copy all" />
      </div>
      <div className="grid grid-cols-2 gap-1.5 font-mono text-[12px] text-neutral-300">
        {codes.map((code) => (
          <span key={code}>{code}</span>
        ))}
      </div>
    </div>
  );
}

function TwoFactorCard() {
  const queryClient = useQueryClient();
  const status = useQuery({
    queryKey: ["two-factor"],
    queryFn: async () => (await securityApi.twoFactor()).data,
  });

  const [setupOpen, setSetupOpen] = useState(false);
  const [setup, setSetup] = useState<{ secret: string; otpauth_uri: string; recovery_codes: string[] } | null>(null);
  const [confirmCode, setConfirmCode] = useState("");
  const [disableOpen, setDisableOpen] = useState(false);
  const [password, setPassword] = useState("");
  const [regenOpen, setRegenOpen] = useState(false);
  const [regenCode, setRegenCode] = useState("");
  const [regenerated, setRegenerated] = useState<string[] | null>(null);

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["two-factor"] });
    void queryClient.invalidateQueries({ queryKey: ["me"] });
    void queryClient.invalidateQueries({ queryKey: ["account-activity"] });
  };

  const begin = useMutation({
    mutationFn: async () => (await securityApi.startTwoFactor()).data,
    onSuccess: (data) => {
      setSetup(data);
      setSetupOpen(true);
      setConfirmCode("");
    },
    onError: (error) => toast.error(message(error, "Unable to start two factor setup")),
  });

  const confirm = useMutation({
    mutationFn: async () => (await securityApi.confirmTwoFactor(confirmCode.trim())).data,
    onSuccess: () => {
      toast.success("Two factor authentication enabled");
      setSetupOpen(false);
      setSetup(null);
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to confirm the code")),
  });

  const disable = useMutation({
    mutationFn: async () => (await securityApi.disableTwoFactor(password)).data,
    onSuccess: () => {
      toast.success("Two factor authentication disabled");
      setDisableOpen(false);
      setPassword("");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to disable two factor")),
  });

  const regenerate = useMutation({
    mutationFn: async () => (await securityApi.regenerateRecoveryCodes({ code: regenCode.trim() })).data,
    onSuccess: (data) => {
      setRegenerated(data.recovery_codes);
      toast.success("New recovery codes generated");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to regenerate recovery codes")),
  });

  if (status.isLoading) {
    return (
      <Card>
        <CardContent className="space-y-2 p-4">
          <Skeleton className="h-4 w-40" />
          <Skeleton className="h-3 w-64" />
        </CardContent>
      </Card>
    );
  }

  const enabled = status.data?.enabled ?? false;

  return (
    <Card>
      <CardHeader className="flex-row items-start justify-between gap-3">
        <div>
          <CardTitle className="flex items-center gap-2">
            <ShieldCheck className="h-3.5 w-3.5 text-neutral-500" /> Two factor authentication
          </CardTitle>
          <CardDescription>
            Protect sign-ins with a time-based one time password from any authenticator app, plus
            single-use recovery codes.
          </CardDescription>
        </div>
        <Badge variant={enabled ? "success" : "outline"}>{enabled ? "Enabled" : "Disabled"}</Badge>
      </CardHeader>
      <CardContent className="space-y-4">
        {status.error ? (
          <ErrorNotice message={message(status.error, "Unable to load two factor status")} />
        ) : null}

        <div className="grid gap-3 sm:grid-cols-2">
          <div className="rounded border border-neutral-900 bg-neutral-950/40 px-3 py-2.5">
            <div className="flex items-center gap-2 text-[11px] text-neutral-400">
              <Smartphone className="h-3 w-3" /> Authenticator
            </div>
            <div className="mt-1 text-[12px] text-neutral-200">
              {enabled ? "TOTP code required at sign-in" : "Not configured"}
            </div>
            <div className="mt-0.5 text-[10px] text-neutral-600">
              {enabled && status.data?.confirmed_at
                ? `Enabled ${formatRelative(status.data.confirmed_at)}`
                : "SHA-1, 6 digits, 30 second period"}
            </div>
          </div>
          <div className="rounded border border-neutral-900 bg-neutral-950/40 px-3 py-2.5">
            <div className="flex items-center gap-2 text-[11px] text-neutral-400">
              <KeyRound className="h-3 w-3" /> Recovery codes
            </div>
            <div className="mt-1 text-[12px] text-neutral-200">
              {enabled ? `${status.data?.recovery_codes_remaining ?? 0} unused` : "—"}
            </div>
            <div className="mt-0.5 text-[10px] text-neutral-600">
              Each code can be used once when the authenticator is unavailable
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          {enabled ? (
            <>
              <Button size="sm" variant="secondary" onClick={() => setDisableOpen(true)}>
                <ShieldOff className="h-3.5 w-3.5" /> Disable
              </Button>
              <Button
                size="sm"
                variant="secondary"
                onClick={() => {
                  setRegenerated(null);
                  setRegenCode("");
                  setRegenOpen(true);
                }}
              >
                <RefreshCw className="h-3.5 w-3.5" /> Regenerate recovery codes
              </Button>
            </>
          ) : (
            <Button size="sm" onClick={() => begin.mutate()} disabled={begin.isPending}>
              <Lock className="h-3.5 w-3.5" /> Enable two factor
            </Button>
          )}
        </div>
      </CardContent>

      <Dialog open={setupOpen} onOpenChange={setSetupOpen}>
        <DialogContent className="max-w-lg">
          <DialogHeader>
            <DialogTitle>Set up two factor authentication</DialogTitle>
            <DialogDescription>
              Add the secret to your authenticator app, then confirm a code. Recovery codes are
              shown only once.
            </DialogDescription>
          </DialogHeader>
          {setup ? (
            <div className="space-y-3">
              <div className="rounded border border-neutral-800 bg-neutral-950/60 p-3">
                <div className="text-[10px] uppercase tracking-[0.1em] text-neutral-600">Secret</div>
                <div className="mt-1 flex items-center justify-between gap-2">
                  <code className="break-all font-mono text-[12px] text-neutral-200">{setup.secret}</code>
                  <CopyButton value={setup.secret} label="Copy" />
                </div>
                <div className="mt-2 flex items-center gap-2">
                  <a
                    href={setup.otpauth_uri}
                    className="inline-flex items-center gap-1 text-[10.5px] text-neutral-500 hover:text-neutral-300"
                  >
                    <Download className="h-3 w-3" /> Open in authenticator app
                  </a>
                </div>
              </div>
              <RecoveryCodes codes={setup.recovery_codes} />
              <div className="space-y-1.5">
                <Label htmlFor="confirm-code">Authenticator code</Label>
                <Input
                  id="confirm-code"
                  value={confirmCode}
                  onChange={(event) => setConfirmCode(event.target.value)}
                  placeholder="123456"
                  inputMode="numeric"
                  maxLength={6}
                  autoComplete="one-time-code"
                />
              </div>
            </div>
          ) : null}
          <DialogFooter>
            <Button variant="ghost" onClick={() => setSetupOpen(false)}>
              Cancel
            </Button>
            <Button
              disabled={confirmCode.trim().length !== 6 || confirm.isPending}
              onClick={() => confirm.mutate()}
            >
              {confirm.isPending ? "Verifying…" : "Verify and enable"}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={disableOpen} onOpenChange={setDisableOpen}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>Disable two factor authentication</DialogTitle>
            <DialogDescription>
              Confirm with your account password. Recovery codes are deleted with the secret.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-1.5">
            <Label htmlFor="disable-password">Password</Label>
            <Input
              id="disable-password"
              type="password"
              value={password}
              onChange={(event) => setPassword(event.target.value)}
              autoComplete="current-password"
            />
          </div>
          <DialogFooter>
            <Button variant="ghost" onClick={() => setDisableOpen(false)}>
              Cancel
            </Button>
            <Button
              variant="destructive"
              disabled={!password || disable.isPending}
              onClick={() => disable.mutate()}
            >
              Disable
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={regenOpen}
        onOpenChange={(open) => {
          setRegenOpen(open);
          if (!open) setRegenerated(null);
        }}
      >
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>Regenerate recovery codes</DialogTitle>
            <DialogDescription>
              Existing codes stop working immediately. Enter a current authenticator code to
              continue.
            </DialogDescription>
          </DialogHeader>
          {regenerated ? (
            <RecoveryCodes codes={regenerated} />
          ) : (
            <div className="space-y-1.5">
              <Label htmlFor="regen-code">Authenticator code</Label>
              <Input
                id="regen-code"
                value={regenCode}
                onChange={(event) => setRegenCode(event.target.value)}
                placeholder="123456"
                inputMode="numeric"
                maxLength={6}
                autoComplete="one-time-code"
              />
            </div>
          )}
          <DialogFooter>
            {regenerated ? (
              <Button onClick={() => setRegenOpen(false)}>
                <Check className="h-3.5 w-3.5" /> Done
              </Button>
            ) : (
              <>
                <Button variant="ghost" onClick={() => setRegenOpen(false)}>
                  Cancel
                </Button>
                <Button
                  disabled={regenCode.trim().length !== 6 || regenerate.isPending}
                  onClick={() => regenerate.mutate()}
                >
                  Regenerate
                </Button>
              </>
            )}
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </Card>
  );
}

function PreferencesCard() {
  const queryClient = useQueryClient();
  const preferences = useQuery({
    queryKey: ["notification-preferences"],
    queryFn: async () => (await securityApi.preferences()).data,
  });
  const [draft, setDraft] = useState<Partial<NotificationPreferences>>({});

  useEffect(() => {
    setDraft({});
  }, [preferences.data]);

  const save = useMutation({
    mutationFn: async (body: Partial<NotificationPreferences>) =>
      (await securityApi.updatePreferences(body)).data,
    onSuccess: (data) => {
      queryClient.setQueryData(["notification-preferences"], data);
      toast.success("Notification preferences saved");
    },
    onError: (error) => toast.error(message(error, "Unable to save preferences")),
  });

  const merged = { ...(preferences.data ?? {}), ...draft } as Partial<NotificationPreferences>;

  return (
    <Card>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          <BellRing className="h-3.5 w-3.5 text-neutral-500" /> Notifications
        </CardTitle>
        <CardDescription>
          Choose which events add an entry to the notification centre. Security events stay on.
        </CardDescription>
      </CardHeader>
      <CardContent className="space-y-1">
        {preferences.isLoading ? (
          <div className="space-y-2">
            {Array.from({ length: 4 }).map((_, index) => (
              <Skeleton key={index} className="h-8 w-full" />
            ))}
          </div>
        ) : preferences.error ? (
          <ErrorNotice message={message(preferences.error, "Unable to load preferences")} />
        ) : (
          PREFERENCE_ORDER.map((key) => {
            const checked = merged[key] ?? true;
            return (
              <div
                key={key}
                className="flex items-center justify-between gap-3 border-b border-neutral-900 py-2 last:border-0"
              >
                <div>
                  <div className="text-[12px] text-neutral-200">
                    {NOTIFICATION_PREFERENCE_LABELS[key]}
                  </div>
                  <div className="font-mono text-[10px] text-neutral-600">{key}</div>
                </div>
                <Switch
                  checked={checked}
                  onCheckedChange={(value) => setDraft((current) => ({ ...current, [key]: value }))}
                  aria-label={NOTIFICATION_PREFERENCE_LABELS[key]}
                />
              </div>
            );
          })
        )}
        <div className="flex items-center justify-between pt-3">
          <span className="text-[10px] text-neutral-600">
            {Object.keys(draft).length} unsaved change{Object.keys(draft).length === 1 ? "" : "s"}
          </span>
          <Button
            size="sm"
            disabled={Object.keys(draft).length === 0 || save.isPending}
            onClick={() => save.mutate(draft)}
          >
            <Check className="h-3.5 w-3.5" /> Save preferences
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}

const KIND_FILTERS = [
  { value: "", label: "All" },
  { value: "account", label: "Account" },
  { value: "server", label: "Servers" },
];

function ActivityCard() {
  const [kind, setKind] = useState("");
  const [page, setPage] = useState(1);

  const activity = useQuery({
    queryKey: ["account-activity", kind, page],
    queryFn: async () =>
      (await securityApi.activity({ page, per_page: 15, kind: kind || undefined })),
  });

  const rows: ActivityEntry[] = activity.data?.data ?? [];

  return (
    <Card>
      <CardHeader className="flex-row items-start justify-between gap-3">
        <div>
          <CardTitle className="flex items-center gap-2">
            <Activity className="h-3.5 w-3.5 text-neutral-500" /> Recent activity
          </CardTitle>
          <CardDescription>
            Everything your account did, from sign-ins to server power actions.
          </CardDescription>
        </div>
        <div className="flex items-center gap-1">
          {KIND_FILTERS.map((filter) => (
            <Button
              key={filter.value}
              size="sm"
              variant={kind === filter.value ? "secondary" : "ghost"}
              className="h-7 px-2 text-[10px]"
              onClick={() => {
                setKind(filter.value);
                setPage(1);
              }}
            >
              {filter.label}
            </Button>
          ))}
        </div>
      </CardHeader>
      <CardContent className="p-0">
        {activity.isLoading ? (
          <div className="space-y-2 p-4">
            {Array.from({ length: 5 }).map((_, index) => (
              <Skeleton key={index} className="h-8 w-full" />
            ))}
          </div>
        ) : activity.error ? (
          <div className="p-4">
            <ErrorNotice message={message(activity.error, "Unable to load activity")} />
          </div>
        ) : rows.length === 0 ? (
          <EmptyState
            icon={<LifeBuoy className="h-6 w-6" />}
            title="No activity yet"
            description="Actions on your account and servers will be recorded here."
          />
        ) : (
          <div className="divide-y divide-neutral-900">
            {rows.map((row, index) => (
              <div
                key={`${row.kind}-${row.created_at}-${index}`}
                className="flex items-center justify-between gap-3 px-4 py-2.5"
              >
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <Badge variant={row.kind === "server" ? "info" : "outline"}>
                      {row.kind === "server" ? row.server_name ?? "server" : "account"}
                    </Badge>
                    <span className="truncate font-mono text-[11px] text-neutral-300">
                      {row.event}
                    </span>
                  </div>
                  {row.detail ? (
                    <div className="mt-0.5 truncate text-[10.5px] text-neutral-600">
                      {row.detail}
                    </div>
                  ) : null}
                </div>
                <div className="shrink-0 text-right text-[10px] text-neutral-600">
                  <div>{formatRelative(row.created_at)}</div>
                  <div className="font-mono text-neutral-700">{formatDateTime(row.created_at)}</div>
                </div>
              </div>
            ))}
          </div>
        )}
        {activity.data ? (
          <Pagination
            page={activity.data.meta.page}
            pages={activity.data.meta.pages}
            total={activity.data.meta.total}
            onPage={setPage}
          />
        ) : null}
      </CardContent>
    </Card>
  );
}

export default function AccountSecurityPage() {
  return (
    <div className="space-y-4">
      <PageHeader
        eyebrow="Account"
        title="Security and activity"
        description="Two factor authentication, notification routing and a full audit trail for your account."
        actions={
          <span className="inline-flex h-7 items-center gap-1.5 rounded border border-neutral-800 px-2.5 text-[10px] text-neutral-400">
            <Lock className="h-3 w-3" /> Server-side sessions
          </span>
        }
      />
      <TwoFactorCard />
      <div className="grid gap-4 lg:grid-cols-2">
        <PreferencesCard />
        <Card>
          <CardHeader>
            <CardTitle className="flex items-center gap-2">
              <Copy className="h-3.5 w-3.5 text-neutral-500" /> Account summary
            </CardTitle>
            <CardDescription>Session and recovery posture for this account.</CardDescription>
          </CardHeader>
          <CardContent>
            <div className="grid grid-cols-2 gap-3">
              <Stat label="Second factor" value="TOTP" hint="SHA-1, 30s period" />
              <Stat label="Sessions" value="Managed" hint="Revoke from the account page" />
            </div>
          </CardContent>
        </Card>
      </div>
      <ActivityCard />
    </div>
  );
}
