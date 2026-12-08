import { lazy, Suspense } from "react";
import { Link, Navigate, Route, Routes } from "react-router-dom";
import { Toaster } from "sonner";
import { ArrowLeft } from "lucide-react";
import { AuthProvider, RequireAdmin, RequireAuth, Splash } from "@/lib/auth";
import { useAuthStore } from "@/stores/auth";
import { AppShell } from "@/components/layout/app-shell";
import { buttonVariants } from "@/components/ui/button";

const LoginPage = lazy(() => import("@/pages/login"));
const RegisterPage = lazy(() => import("@/pages/register"));
const DashboardPage = lazy(() => import("@/pages/dashboard"));
const AccountPage = lazy(() => import("@/pages/account"));

const ServerLayout = lazy(() => import("@/pages/server/layout"));
const ConsolePage = lazy(() => import("@/pages/server/console"));
const FilesPage = lazy(() => import("@/pages/server/files"));
const StartupPage = lazy(() => import("@/pages/server/startup"));
const BackupsPage = lazy(() => import("@/pages/server/backups"));
const SchedulesPage = lazy(() => import("@/pages/server/schedules"));
const NetworkPage = lazy(() => import("@/pages/server/network"));
const SubusersPage = lazy(() => import("@/pages/server/subusers"));
const ServerSettingsPage = lazy(() => import("@/pages/server/settings"));
const DatabasesPage = lazy(() => import("@/pages/server/databases"));
const InsightsPage = lazy(() => import("@/pages/server/insights"));
const AutomationPage = lazy(() => import("@/pages/server/automation"));
const WebhooksPage = lazy(() => import("@/pages/server/webhooks"));
const ActivityPage = lazy(() => import("@/pages/server/activity"));

const SupportPage = lazy(() => import("@/pages/support"));
const AccountSecurityPage = lazy(() => import("@/pages/account-security"));

const AdminOverviewPage = lazy(() => import("@/pages/admin/overview"));
const AdminUsersPage = lazy(() => import("@/pages/admin/users"));
const AdminServersPage = lazy(() => import("@/pages/admin/servers"));
const AdminNodesPage = lazy(() => import("@/pages/admin/nodes"));
const AdminNodePage = lazy(() => import("@/pages/admin/node"));
const AdminSettingsPage = lazy(() => import("@/pages/admin/settings"));
const AdminAuditPage = lazy(() => import("@/pages/admin/audit"));
const AdminEggsPage = lazy(() => import("@/pages/admin/eggs"));
const AdminEggImportPage = lazy(() => import("@/pages/admin/egg-import"));
const AdminEggEditorPage = lazy(() => import("@/pages/admin/egg-editor"));
const AdminSupportPage = lazy(() => import("@/pages/admin/support"));
const AdminAnnouncementsPage = lazy(() => import("@/pages/admin/announcements"));
const AdminDatabaseHostsPage = lazy(() => import("@/pages/admin/database-hosts"));
const AdminSystemPage = lazy(() => import("@/pages/admin/system"));
const AdminPlansPage = lazy(() => import("@/pages/admin/plans"));
const AdminInvitesPage = lazy(() => import("@/pages/admin/invites"));

function LoginRoute() {
  const user = useAuthStore((state) => state.user);
  if (user) return <Navigate to="/" replace />;
  return <LoginPage />;
}

function RegisterRoute() {
  const user = useAuthStore((state) => state.user);
  if (user) return <Navigate to="/" replace />;
  return <RegisterPage />;
}

function NotFound() {
  return (
    <div className="flex min-h-[60vh] flex-col items-center justify-center text-center">
      <div className="font-mono text-[11px] uppercase tracking-[0.2em] text-neutral-600">404</div>
      <h1 className="mt-2 text-xl font-medium text-neutral-100">Page not found</h1>
      <p className="mt-1 text-xs text-neutral-500">The page you requested does not exist in this panel.</p>
      <Link to="/" className={buttonVariants({ variant: "secondary", size: "sm" }) + " mt-5"}>
        <ArrowLeft className="h-3.5 w-3.5" /> Back to overview
      </Link>
    </div>
  );
}

export default function App() {
  return (
    <AuthProvider>
      <Suspense fallback={<Splash />}>
        <Routes>
          <Route path="/login" element={<LoginRoute />} />
          <Route path="/register" element={<RegisterRoute />} />

          <Route element={<RequireAuth />}>
            <Route element={<AppShell />}>
              <Route index element={<DashboardPage />} />
              <Route path="account" element={<AccountPage />} />
              <Route path="account/security" element={<AccountSecurityPage />} />
              <Route path="support" element={<SupportPage />} />

              <Route path="servers/:uuid" element={<ServerLayout />}>
                <Route index element={<Navigate to="console" replace />} />
                <Route path="console" element={<ConsolePage />} />
                <Route path="files" element={<FilesPage />} />
                <Route path="startup" element={<StartupPage />} />
                <Route path="backups" element={<BackupsPage />} />
                <Route path="schedules" element={<SchedulesPage />} />
                <Route path="network" element={<NetworkPage />} />
                <Route path="subusers" element={<SubusersPage />} />
                <Route path="databases" element={<DatabasesPage />} />
                <Route path="insights" element={<InsightsPage />} />
                <Route path="automation" element={<AutomationPage />} />
                <Route path="webhooks" element={<WebhooksPage />} />
                <Route path="activity" element={<ActivityPage />} />
                <Route path="settings" element={<ServerSettingsPage />} />
              </Route>

              <Route path="admin" element={<RequireAdmin />}>
                <Route index element={<AdminOverviewPage />} />
                <Route path="servers" element={<AdminServersPage />} />
                <Route path="nodes" element={<AdminNodesPage />} />
                <Route path="nodes/:id" element={<AdminNodePage />} />
                <Route path="eggs" element={<AdminEggsPage />} />
                <Route path="eggs/import" element={<AdminEggImportPage />} />
                <Route path="eggs/:id" element={<AdminEggEditorPage />} />
                <Route path="users" element={<AdminUsersPage />} />
                <Route path="invites" element={<AdminInvitesPage />} />
                <Route path="support" element={<AdminSupportPage />} />
                <Route path="announcements" element={<AdminAnnouncementsPage />} />
                <Route path="database-hosts" element={<AdminDatabaseHostsPage />} />
                <Route path="plans" element={<AdminPlansPage />} />
                <Route path="system" element={<AdminSystemPage />} />
                <Route path="audit" element={<AdminAuditPage />} />
                <Route path="settings" element={<AdminSettingsPage />} />
              </Route>

              <Route path="*" element={<NotFound />} />
            </Route>
          </Route>
        </Routes>
      </Suspense>
      <Toaster
        theme="dark"
        position="bottom-right"
        toastOptions={{
          style: {
            background: "hsl(var(--popover))",
            border: "1px solid hsl(var(--border))",
            color: "hsl(var(--foreground))",
            fontSize: "12px",
            borderRadius: "6px",
          },
        }}
      />
    </AuthProvider>
  );
}
