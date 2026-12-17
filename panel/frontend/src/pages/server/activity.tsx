import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Download, History, Search } from "lucide-react";
import { api } from "@/lib/api";
import { dataApi, downloadUrl } from "@/lib/features/data";
import { formatDateTime, formatRelative } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import {
  EmptyState,
  ErrorNotice,
  LoadingTable,
  Pagination,
} from "@/components/common";
import { useServer } from "./layout";

const perPage = 25;

export default function ActivityPage() {
  const { server } = useServer();
  const uuid = server.uuid;
  const [page, setPage] = useState(1);
  const [filter, setFilter] = useState("");

  const activity = useQuery({
    queryKey: ["server-activity", uuid, page],
    queryFn: async () => api.client.activity(uuid, { page, per_page: perPage }),
    enabled: Boolean(uuid),
  });

  const meta = activity.data?.meta;
  const needle = filter.trim().toLowerCase();
  const entries = (activity.data?.data ?? []).filter((entry) => {
    if (!needle) return true;
    const haystack = [
      entry.event,
      entry.username ?? "",
      JSON.stringify(entry.metadata ?? {}),
    ]
      .join(" ")
      .toLowerCase();
    return haystack.includes(needle);
  });

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-end justify-between gap-3">
        <div>
          <h2 className="text-sm font-medium text-neutral-100">Activity</h2>
          <p className="mt-0.5 text-xs text-neutral-500">
            Every action taken on this server, recorded with actor and source address.
          </p>
        </div>
        <div className="flex w-full flex-wrap items-center gap-2 sm:w-auto">
          <div className="relative w-full sm:w-64">
            <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-neutral-600" />
            <Input
              value={filter}
              onChange={(event) => setFilter(event.target.value)}
              placeholder="Filter this page…"
              className="h-8 pl-8 text-xs"
            />
          </div>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => downloadUrl(dataApi.activityExportUrl(uuid))}
          >
            <Download className="h-3.5 w-3.5" /> Export CSV
          </Button>
        </div>
      </div>

      <Card>
        {activity.isLoading ? (
          <LoadingTable rows={8} columns={4} />
        ) : activity.error ? (
          <div className="p-3">
            <ErrorNotice
              message={activity.error instanceof Error ? activity.error.message : "Unable to load activity"}
            />
          </div>
        ) : entries.length === 0 ? (
          <EmptyState
            icon={<History className="h-7 w-7" />}
            title={needle ? "No matching activity" : "No activity yet"}
            description={
              needle
                ? "No entry on this page contains that text. Clear the filter or move to another page."
                : "Power actions, file changes, backups and console access appear here as they happen."
            }
          />
        ) : (
          <div className="divide-y divide-neutral-900">
            {entries.map((entry) => (
              <div key={entry.id} className="flex flex-wrap items-start gap-3 px-4 py-3">
                <div className="w-40 shrink-0">
                  <div className="text-[11.5px] text-neutral-300">
                    {formatRelative(entry.created_at)}
                  </div>
                  <div className="text-[10px] text-neutral-600">
                    {formatDateTime(entry.created_at)}
                  </div>
                </div>
                <Badge variant="outline" className="normal-case tracking-normal">
                  {entry.event}
                </Badge>
                <div className="min-w-0 flex-1">
                  <div className="truncate text-[11.5px] text-neutral-400">
                    {entry.username ? `by ${entry.username}` : "by system"}
                  </div>
                  {Object.keys(entry.metadata ?? {}).length > 0 ? (
                    <pre className="mt-1 max-h-24 overflow-auto whitespace-pre-wrap break-all rounded border border-neutral-900 bg-neutral-950/60 px-2 py-1.5 font-mono text-[10px] leading-relaxed text-neutral-500">
                      {JSON.stringify(entry.metadata, null, 2)}
                    </pre>
                  ) : null}
                </div>
                <span className="font-mono text-[10px] text-neutral-700">{entry.ip || "—"}</span>
              </div>
            ))}
          </div>
        )}
        {meta ? (
          <Pagination page={meta.page} pages={meta.pages} total={meta.total} onPage={setPage} />
        ) : null}
      </Card>
    </div>
  );
}
