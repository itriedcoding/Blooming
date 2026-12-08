import { useEffect, type ReactNode } from "react";
import { Navigate, Outlet, useLocation } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { api, ApiError } from "./api";
import { useAuthStore } from "@/stores/auth";

export const ME_QUERY_KEY = ["me"] as const;

export function useMe() {
  return useQuery({
    queryKey: ME_QUERY_KEY,
    queryFn: async () => (await api.auth.me()).data,
    retry: false,
    staleTime: 15_000,
    refetchOnWindowFocus: false,
  });
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const setSession = useAuthStore((state) => state.setSession);
  const clear = useAuthStore((state) => state.clear);
  const queryClient = useQueryClient();
  const query = useMe();

  useEffect(() => {
    if (query.data) setSession(query.data);
  }, [query.data, setSession]);

  useEffect(() => {
    if (query.error instanceof ApiError && query.error.status === 401) clear();
  }, [query.error, clear]);

  useEffect(() => {
    const handler = () => {
      clear();
      queryClient.clear();
    };
    window.addEventListener("blooming:unauthorized", handler);
    return () => window.removeEventListener("blooming:unauthorized", handler);
  }, [clear, queryClient]);

  return <>{children}</>;
}

export function RequireAuth() {
  const user = useAuthStore((state) => state.user);
  const location = useLocation();
  const query = useMe();

  // Wait for both the query and the store effect: query.data alone is not
  // enough because AuthProvider writes the session in an effect, and a hard
  // load must not flash through /login before that effect runs.
  if (!user && (query.isLoading || query.data)) return <Splash />;
  if (!user) {
    return <Navigate to="/login" replace state={{ from: location.pathname }} />;
  }
  return <Outlet />;
}

export function RequireAdmin() {
  const permissions = useAuthStore((state) => state.permissions);
  const query = useMe();
  // On a hard load the session query resolves before the store effect runs;
  // wait for it instead of bouncing every /admin deep link to the dashboard.
  if (query.isLoading) return <Splash />;
  if (!permissions.admin && !query.data?.permissions.admin) {
    return <Navigate to="/" replace />;
  }
  return <Outlet />;
}

export function Splash() {
  return (
    <div className="flex min-h-screen items-center justify-center bg-background">
      <div className="flex items-center gap-3 text-sm text-neutral-500">
        <span className="h-4 w-4 animate-spin rounded-full border border-neutral-700 border-t-white" />
        Loading Blooming
      </div>
    </div>
  );
}
