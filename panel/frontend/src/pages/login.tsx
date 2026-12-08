import { useState, type FormEvent } from "react";
import { Link, useLocation, useNavigate } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowRight, Boxes, Cpu, Lock, Megaphone, ShieldCheck, Terminal } from "lucide-react";
import { api, ApiError } from "@/lib/api";
import { securityApi } from "@/lib/features/security";
import { ME_QUERY_KEY } from "@/lib/auth";
import { useAuthStore } from "@/stores/auth";
import { Logo } from "@/components/layout/app-shell";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ErrorNotice, Spinner } from "@/components/common";

const capabilities = [
  { icon: Terminal, label: "Live console", detail: "WebSocket streaming with command history" },
  { icon: Boxes, label: "Egg compatible", detail: "Import any Pterodactyl egg and deploy it" },
  { icon: Cpu, label: "Rust control plane", detail: "Axum panel, native Docker daemon" },
  { icon: ShieldCheck, label: "Isolated by default", detail: "cgroups v2, namespaces, scoped API keys" },
];

export default function LoginPage() {
  const [username, setUsername] = useState("");
  const [password, setPassword] = useState("");
  const [totp, setTotp] = useState("");
  const [challenge, setChallenge] = useState(false);
  const navigate = useNavigate();
  const location = useLocation();
  const queryClient = useQueryClient();
  const setSession = useAuthStore((state) => state.setSession);

  const site = useQuery({
    queryKey: ["site-info"],
    queryFn: async () => (await api.auth.site()).data,
    staleTime: 60_000,
  });

  const mutation = useMutation({
    mutationFn: () =>
      securityApi.login({
        username,
        password,
        ...(totp.trim() ? { totp: totp.trim() } : {}),
      }),
    onError: (error) => {
      if (
        error instanceof ApiError &&
        (error.code === "TwoFactorRequired" || error.code === "TwoFactorInvalid")
      ) {
        setChallenge(true);
      }
    },
    onSuccess: async () => {
      const me = await queryClient.fetchQuery({
        queryKey: ME_QUERY_KEY,
        queryFn: async () => (await api.auth.me()).data,
      });
      setSession(me);
      const state = location.state as { from?: string } | null;
      const target = state?.from && state.from !== "/login" ? state.from : "/";
      navigate(target, { replace: true });
    },
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!username || !password) return;
    if (challenge && !totp.trim()) return;
    mutation.mutate();
  };

  const apiError = mutation.error instanceof ApiError ? mutation.error : null;
  const error =
    apiError && apiError.code !== "TwoFactorRequired" && apiError.code !== "TwoFactorInvalid"
      ? apiError.message
      : null;

  return (
    <div className="grid min-h-screen bg-background lg:grid-cols-[1.05fr_1fr]">
      <div className="relative hidden flex-col justify-between overflow-hidden border-r border-neutral-900 p-10 lg:flex">
        <div className="panel-grid pointer-events-none absolute inset-0 opacity-60" />
        <div className="pointer-events-none absolute -left-24 top-1/3 h-72 w-72 rounded-full bg-primary/[0.04] blur-3xl" />
        <div className="relative">
          <Logo />
        </div>

        <div className="relative max-w-md">
          <div className="mb-5 inline-flex items-center gap-2 rounded border border-neutral-800 bg-neutral-950/70 px-2 py-1 text-[10px] uppercase tracking-[0.12em] text-neutral-500">
            <span className="h-1 w-1 rounded-full bg-emerald-400" />
            Self-hosted game infrastructure
          </div>
          <h1 className="text-[34px] font-medium leading-[1.1] tracking-tight text-neutral-100">
            Game hosting,
            <br />
            without the weight.
          </h1>
          <p className="mt-4 text-[13px] leading-relaxed text-neutral-500">
            A lightweight Pterodactyl alternative: Rust panel, native Docker daemon, and full egg
            compatibility. Deploy, monitor and manage every server from one control plane.
          </p>

          <div className="mt-8 grid grid-cols-2 gap-px overflow-hidden rounded-md border border-neutral-900 bg-neutral-900">
            {capabilities.map((item) => (
              <div key={item.label} className="bg-background p-3.5">
                <item.icon className="h-3.5 w-3.5 text-neutral-500" />
                <div className="mt-2 text-[12px] font-medium text-neutral-200">{item.label}</div>
                <div className="mt-0.5 text-[10.5px] leading-relaxed text-neutral-600">{item.detail}</div>
              </div>
            ))}
          </div>
        </div>

        <div className="relative flex items-center justify-between text-[10px] uppercase tracking-[0.12em] text-neutral-700">
          <span>Blooming Panel {site.data?.version ?? "1.1.0"}</span>
          <a href="/docs/" className="transition-colors hover:text-neutral-400">
            Documentation
          </a>
        </div>
      </div>

      <div className="flex flex-col">
        <div className="flex h-16 items-center justify-between border-b border-neutral-900 px-6 lg:hidden">
          <Logo />
          <a href="/docs/" className="text-[11px] text-neutral-500 hover:text-neutral-300">
            Docs
          </a>
        </div>

        <div className="flex flex-1 items-center justify-center px-5 py-12">
          <div className="w-full max-w-[340px]">
            <div className="mb-7">
              <div className="mb-3 flex h-9 w-9 items-center justify-center rounded-md border border-neutral-800 bg-neutral-900">
                <Lock className="h-4 w-4 text-neutral-400" />
              </div>
              <h2 className="text-[20px] font-medium tracking-tight text-neutral-100">
                Sign in to {site.data?.panel_name ?? "Blooming"}
              </h2>
              <p className="mt-1 text-[12.5px] text-neutral-500">
                Use your panel account to access your servers.
              </p>
            </div>

            {site.data?.login_announcement ? (
              <div className="mb-4 flex items-start gap-2 rounded-md border border-sky-900/60 bg-sky-950/20 px-3 py-2.5 text-xs leading-relaxed text-sky-200">
                <Megaphone className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                <span>{site.data.login_announcement}</span>
              </div>
            ) : null}

            {site.data?.maintenance_mode ? (
              <div className="mb-4 flex items-start gap-2 rounded-md border border-amber-900/60 bg-amber-950/20 px-3 py-2.5 text-xs leading-relaxed text-amber-200">
                <ShieldCheck className="mt-0.5 h-3.5 w-3.5 shrink-0" />
                <span>
                  {site.data.maintenance_message ||
                    "The panel is in maintenance mode. Only administrators can sign in."}
                </span>
              </div>
            ) : null}

            <form onSubmit={submit} className="space-y-4">
              {error ? <ErrorNotice message={error} /> : null}

              <div className="space-y-1.5">
                <Label htmlFor="username">Username or email</Label>
                <Input
                  id="username"
                  autoFocus
                  autoComplete="username"
                  placeholder="you@example.com"
                  value={username}
                  onChange={(event) => {
                    setUsername(event.target.value);
                    setChallenge(false);
                    setTotp("");
                  }}
                  required
                />
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="password">Password</Label>
                <Input
                  id="password"
                  type="password"
                  autoComplete="current-password"
                  placeholder="••••••••••••"
                  value={password}
                  onChange={(event) => {
                    setPassword(event.target.value);
                    setChallenge(false);
                    setTotp("");
                  }}
                  required
                />
              </div>

              {challenge ? (
                <div className="space-y-1.5">
                  <Label htmlFor="totp">Two factor code</Label>
                  <Input
                    id="totp"
                    value={totp}
                    onChange={(event) => setTotp(event.target.value)}
                    placeholder="123456 or recovery code"
                    inputMode="numeric"
                    autoComplete="one-time-code"
                    autoFocus
                    required
                  />
                  <p className="text-[10.5px] leading-relaxed text-neutral-500">
                    {apiError?.code === "TwoFactorInvalid"
                      ? "That code was not accepted. Codes rotate every 30 seconds."
                      : "Enter the 6-digit code from your authenticator, or a recovery code."}
                  </p>
                </div>
              ) : null}

              <Button type="submit" className="mt-1 w-full justify-between" disabled={mutation.isPending}>
                <span>{mutation.isPending ? "Signing in…" : "Sign in"}</span>
                {mutation.isPending ? <Spinner className="border-primary-foreground/30 border-t-primary-foreground" /> : <ArrowRight className="h-4 w-4" />}
              </Button>
            </form>

            {site.data?.allow_registration ? (
              <div className="mt-6 text-center text-[12px] text-neutral-500">
                New to {site.data.panel_name}?{" "}
                <Link to="/register" className="text-neutral-200 underline-offset-2 hover:underline">
                  Create an account
                </Link>
              </div>
            ) : null}

            <div className="mt-6 border-t border-neutral-900 pt-4 text-[10.5px] leading-relaxed text-neutral-600">
              Sessions are stored server-side and bound to an HttpOnly cookie. API access uses
              scoped keys created from your account page.
            </div>
          </div>
        </div>

        <div className="border-t border-neutral-900 px-6 py-4 text-[10px] text-neutral-700">
          Blooming is self-hosted software. Contact your administrator if you cannot sign in.
        </div>
      </div>
    </div>
  );
}
