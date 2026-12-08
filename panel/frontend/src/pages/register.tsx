import { useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { ArrowRight, Megaphone, UserPlus } from "lucide-react";
import { api, ApiError } from "@/lib/api";
import { ME_QUERY_KEY } from "@/lib/auth";
import { useAuthStore } from "@/stores/auth";
import { Logo } from "@/components/layout/app-shell";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { ErrorNotice, Spinner } from "@/components/common";

export default function RegisterPage() {
  const [username, setUsername] = useState("");
  const [email, setEmail] = useState("");
  const [nameFirst, setNameFirst] = useState("");
  const [nameLast, setNameLast] = useState("");
  const [password, setPassword] = useState("");
  const [inviteCode, setInviteCode] = useState("");
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const setSession = useAuthStore((state) => state.setSession);

  const site = useQuery({
    queryKey: ["site-info"],
    queryFn: async () => (await api.auth.site()).data,
    staleTime: 60_000,
  });

  const mutation = useMutation({
    mutationFn: () =>
      api.auth.register({
        username: username.trim(),
        email: email.trim(),
        password,
        name_first: nameFirst.trim() || undefined,
        name_last: nameLast.trim() || undefined,
        invite_code: inviteCode.trim() || undefined,
      }),
    onSuccess: async () => {
      const me = await queryClient.fetchQuery({
        queryKey: ME_QUERY_KEY,
        queryFn: async () => (await api.auth.me()).data,
      });
      setSession(me);
      navigate("/", { replace: true });
    },
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!username.trim() || !email.trim() || password.length < 8) return;
    mutation.mutate();
  };

  const error = mutation.error instanceof ApiError ? mutation.error.message : null;
  const panelName = site.data?.panel_name ?? "Blooming";
  const registrationClosed = site.data ? !site.data.allow_registration : false;

  return (
    <div className="flex min-h-screen flex-col bg-background">
      <div className="flex h-16 items-center justify-between border-b border-neutral-900 px-6">
        <Logo />
        <Link to="/login" className="text-[11px] text-neutral-500 hover:text-neutral-300">
          Already have an account? Sign in
        </Link>
      </div>

      <div className="flex flex-1 items-center justify-center px-5 py-12">
        <div className="w-full max-w-[380px]">
          <div className="mb-7">
            <div className="mb-3 flex h-9 w-9 items-center justify-center rounded-md border border-neutral-800 bg-neutral-900">
              <UserPlus className="h-4 w-4 text-neutral-400" />
            </div>
            <h2 className="text-[20px] font-medium tracking-tight text-neutral-100">
              Create your {panelName} account
            </h2>
            <p className="mt-1 text-[12.5px] text-neutral-500">
              {registrationClosed
                ? "Registration is invite-only on this panel. Enter a valid invite code to continue."
                : "Register to manage your game servers from this panel."}
            </p>
          </div>

          {site.data?.login_announcement ? (
            <div className="mb-4 flex items-start gap-2 rounded-md border border-sky-900/60 bg-sky-950/20 px-3 py-2.5 text-xs leading-relaxed text-sky-200">
              <Megaphone className="mt-0.5 h-3.5 w-3.5 shrink-0" />
              <span>{site.data.login_announcement}</span>
            </div>
          ) : null}

          <form onSubmit={submit} className="space-y-4">
            {error ? <ErrorNotice message={error} /> : null}

            <div className="grid grid-cols-2 gap-3">
              <div className="space-y-1.5">
                <Label htmlFor="reg-first">First name</Label>
                <Input
                  id="reg-first"
                  autoComplete="given-name"
                  value={nameFirst}
                  onChange={(event) => setNameFirst(event.target.value)}
                />
              </div>
              <div className="space-y-1.5">
                <Label htmlFor="reg-last">Last name</Label>
                <Input
                  id="reg-last"
                  autoComplete="family-name"
                  value={nameLast}
                  onChange={(event) => setNameLast(event.target.value)}
                />
              </div>
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="reg-username">Username</Label>
              <Input
                id="reg-username"
                autoFocus
                autoComplete="username"
                placeholder="3-32 letters, numbers or underscores"
                value={username}
                onChange={(event) => setUsername(event.target.value)}
                required
              />
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="reg-email">Email</Label>
              <Input
                id="reg-email"
                type="email"
                autoComplete="email"
                placeholder="you@example.com"
                value={email}
                onChange={(event) => setEmail(event.target.value)}
                required
              />
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="reg-password">Password</Label>
              <Input
                id="reg-password"
                type="password"
                autoComplete="new-password"
                placeholder="At least 8 characters"
                value={password}
                onChange={(event) => setPassword(event.target.value)}
                required
              />
            </div>

            <div className="space-y-1.5">
              <Label htmlFor="reg-invite">Invite code {registrationClosed ? "" : "(optional)"}</Label>
              <Input
                id="reg-invite"
                placeholder="BLM-XXXXXXXXXX"
                value={inviteCode}
                onChange={(event) => setInviteCode(event.target.value)}
                required={registrationClosed}
              />
            </div>

            <Button type="submit" className="mt-1 w-full justify-between" disabled={mutation.isPending}>
              <span>{mutation.isPending ? "Creating account…" : "Create account"}</span>
              {mutation.isPending ? (
                <Spinner className="border-primary-foreground/30 border-t-primary-foreground" />
              ) : (
                <ArrowRight className="h-4 w-4" />
              )}
            </Button>
          </form>

          <div className="mt-6 border-t border-neutral-900 pt-4 text-[10.5px] leading-relaxed text-neutral-600">
            Accounts are created instantly and signed in. Server slots and limits are set by the
            panel defaults; an administrator can raise them later.
          </div>
        </div>
      </div>
    </div>
  );
}
