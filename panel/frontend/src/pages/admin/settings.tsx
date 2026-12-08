import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Lock, Save, ShieldAlert } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { useAuthStore } from "@/stores/auth";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { Textarea } from "@/components/ui/textarea";
import { Badge } from "@/components/ui/badge";
import { ErrorNotice, LoadingTable, PageHeader, Spinner } from "@/components/common";

interface SettingsForm {
  panelName: string;
  maintenance: boolean;
  maintenanceMessage: string;
  registration: boolean;
  announcement: string;
  serverLimit: string;
  sftpPort: string;
}

const defaults: SettingsForm = {
  panelName: "Blooming",
  maintenance: false,
  maintenanceMessage: "",
  registration: false,
  announcement: "",
  serverLimit: "5",
  sftpPort: "2022",
};

function text(value: unknown, fallback = ""): string {
  return typeof value === "string" ? value : fallback;
}

function bool(value: unknown, fallback = false): boolean {
  return typeof value === "boolean" ? value : fallback;
}

function message(error: unknown, fallback: string): string {
  return error instanceof ApiError ? error.message : fallback;
}

export default function AdminSettingsPage() {
  const queryClient = useQueryClient();
  const rootAdmin = useAuthStore((state) => state.permissions.root_admin);
  const setSession = useAuthStore((state) => state.setSession);
  const [form, setForm] = useState<SettingsForm>(defaults);

  const settings = useQuery({
    queryKey: ["admin-settings"],
    queryFn: async () => (await api.admin.settings()).data,
  });

  useEffect(() => {
    if (!settings.data) return;
    const data = settings.data;
    setForm({
      panelName: text(data.panel_name, defaults.panelName),
      maintenance: bool(data.maintenance_mode),
      maintenanceMessage: text(data.maintenance_message),
      registration: bool(data.allow_registration),
      announcement: text(data.login_announcement),
      serverLimit: String(
        typeof data.default_server_limit === "number" ? data.default_server_limit : defaults.serverLimit,
      ),
      sftpPort: String(typeof data.sftp_port === "number" ? data.sftp_port : defaults.sftpPort),
    });
  }, [settings.data]);

  const save = useMutation({
    mutationFn: () =>
      api.admin.updateSettings({
        panel_name: form.panelName.trim(),
        maintenance_mode: form.maintenance,
        maintenance_message: form.maintenanceMessage.trim(),
        allow_registration: form.registration,
        login_announcement: form.announcement.trim(),
        default_server_limit: Number(form.serverLimit),
        sftp_port: Number(form.sftpPort),
      }),
    onSuccess: async (result) => {
      toast.success("Panel settings saved");
      void queryClient.invalidateQueries({ queryKey: ["admin-settings"] });
      void queryClient.invalidateQueries({ queryKey: ["admin-stats"] });
      const me = await queryClient.fetchQuery({
        queryKey: ["me"],
        queryFn: async () => (await api.auth.me()).data,
      });
      setSession({
        ...me,
        panel: {
          name: text(result.data.panel_name, me.panel.name),
          maintenance: bool(result.data.maintenance_mode, me.panel.maintenance),
        },
      });
    },
    onError: (error) => toast.error(message(error, "Unable to save settings")),
  });

  if (settings.isLoading) {
    return (
      <div>
        <PageHeader eyebrow="Administration" title="Panel settings" />
        <Card>
          <LoadingTable rows={6} columns={2} />
        </Card>
      </div>
    );
  }

  if (settings.error || !settings.data) {
    return (
      <div>
        <PageHeader eyebrow="Administration" title="Panel settings" />
        <ErrorNotice message={message(settings.error, "Unable to load settings")} />
      </div>
    );
  }

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Panel settings"
        description="Branding, access policy and infrastructure defaults for this panel."
        actions={
          <>
            <Badge variant={rootAdmin ? "outline" : "warning"}>
              {rootAdmin ? "Root administrator" : "Read only"}
            </Badge>
            <Button
              size="sm"
              disabled={!rootAdmin || save.isPending}
              onClick={() => save.mutate()}
            >
              {save.isPending ? <Spinner className="border-primary-foreground/30 border-t-primary-foreground" /> : <Save className="h-3.5 w-3.5" />}
              Save settings
            </Button>
          </>
        }
      />

      {!rootAdmin ? (
        <div className="mb-4 flex items-start gap-2 rounded border border-amber-900/60 bg-amber-950/20 px-3 py-2.5 text-xs text-amber-300">
          <Lock className="mt-0.5 h-3.5 w-3.5 shrink-0" />
          Only a root administrator can change panel settings. Values shown here are current.
        </div>
      ) : null}

      {save.error ? (
        <div className="mb-4">
          <ErrorNotice message={message(save.error, "Unable to save settings")} />
        </div>
      ) : null}

      <div className="grid gap-4 xl:grid-cols-2">
        <Card>
          <CardHeader>
            <CardTitle>Identity</CardTitle>
            <CardDescription>
              The panel name appears in the sidebar, login screen and browser title.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <div className="space-y-1.5">
              <Label htmlFor="panel-name">Panel name</Label>
              <Input
                id="panel-name"
                value={form.panelName}
                maxLength={60}
                disabled={!rootAdmin}
                onChange={(event) => setForm({ ...form, panelName: event.target.value })}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="sftp-port">Displayed SFTP port</Label>
              <Input
                id="sftp-port"
                type="number"
                min={1}
                max={65535}
                value={form.sftpPort}
                disabled={!rootAdmin}
                onChange={(event) => setForm({ ...form, sftpPort: event.target.value })}
              />
              <p className="text-[10px] leading-relaxed text-neutral-600">
                Shown to clients on server pages. The daemon&apos;s own SFTP bind address is set in
                its config.toml and must match.
              </p>
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="server-limit">Default server slots for new users</Label>
              <Input
                id="server-limit"
                type="number"
                min={0}
                max={10000}
                value={form.serverLimit}
                disabled={!rootAdmin}
                onChange={(event) => setForm({ ...form, serverLimit: event.target.value })}
              />
            </div>
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>Registration</CardTitle>
            <CardDescription>
              Controls whether new accounts can be created from the panel API.
            </CardDescription>
          </CardHeader>
          <CardContent>
            <div className="flex items-center justify-between gap-4 rounded border border-neutral-900 px-3 py-3">
              <div>
                <div className="text-[12.5px] text-neutral-200">Allow registration</div>
                <div className="mt-0.5 text-[10.5px] text-neutral-600">
                  Admins can always create users from the admin panel.
                </div>
              </div>
              <Switch
                checked={form.registration}
                disabled={!rootAdmin}
                onCheckedChange={(checked) => setForm({ ...form, registration: checked })}
              />
            </div>
            <div className="mt-3 space-y-1.5">
              <Label htmlFor="login-announcement">Login page announcement</Label>
              <Textarea
                id="login-announcement"
                value={form.announcement}
                maxLength={1000}
                disabled={!rootAdmin}
                onChange={(event) => setForm({ ...form, announcement: event.target.value })}
                placeholder="Shown above the sign-in and registration forms. Leave empty to hide it."
                className="min-h-[60px]"
              />
              <p className="text-right text-[10px] text-neutral-700">
                {form.announcement.length}/1000
              </p>
            </div>
          </CardContent>
        </Card>

        <Card className="xl:col-span-2">
          <CardHeader>
            <CardTitle className="flex items-center gap-2">
              <ShieldAlert className="h-4 w-4 text-amber-400" /> Maintenance mode
            </CardTitle>
            <CardDescription>
              When enabled, non-administrator sessions are blocked from client endpoints. Server
              processes keep running; only the panel is restricted.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            <div className="flex items-center justify-between gap-4 rounded border border-neutral-900 px-3 py-3">
              <div>
                <div className="text-[12.5px] text-neutral-200">Enable maintenance mode</div>
                <div className="mt-0.5 text-[10.5px] text-neutral-600">
                  Applies to all non-admin accounts immediately.
                </div>
              </div>
              <Switch
                checked={form.maintenance}
                disabled={!rootAdmin}
                onCheckedChange={(checked) => setForm({ ...form, maintenance: checked })}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="maintenance-message">Maintenance message</Label>
              <Textarea
                id="maintenance-message"
                value={form.maintenanceMessage}
                maxLength={500}
                disabled={!rootAdmin}
                onChange={(event) => setForm({ ...form, maintenanceMessage: event.target.value })}
                placeholder="We are upgrading the panel. Servers continue to run."
                className="min-h-[70px]"
              />
              <p className="text-right text-[10px] text-neutral-700">
                {form.maintenanceMessage.length}/500
              </p>
            </div>
          </CardContent>
        </Card>
      </div>

      <p className="mt-5 text-[10.5px] leading-relaxed text-neutral-600">
        Settings are stored in PostgreSQL and read on each request; no panel restart is required.
        Daemon-side values such as TLS and bind addresses live in each node&apos;s config.toml.
      </p>
    </div>
  );
}
