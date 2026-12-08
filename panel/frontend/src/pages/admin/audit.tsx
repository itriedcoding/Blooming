import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Download, Eraser, ScrollText } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { systemApi } from "@/lib/features/system";
import { useAuthStore } from "@/stores/auth";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { formatDateTime, formatRelative } from "@/lib/utils";
import type { AuditEntry } from "@/lib/types";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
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
} from "@/components/common";

export default function AdminAuditPage() {
  const queryClient = useQueryClient();
  const isRoot = useAuthStore((state) => state.user?.root_admin ?? false);
  const [page, setPage] = useState(1);
  const [event, setEvent] = useState("");
  const [actor, setActor] = useState("");
  const [selected, setSelected] = useState<AuditEntry | null>(null);
  const [purgeOpen, setPurgeOpen] = useState(false);
  const [retentionDays, setRetentionDays] = useState("90");

  const purge = useMutation({
    mutationFn: (days: number) => systemApi.purgeAudit(days),
    onSuccess: (result) => {
      toast.success(
        `Removed ${result.data.removed} ${result.data.removed === 1 ? "entry" : "entries"}`,
      );
      setPurgeOpen(false);
      void queryClient.invalidateQueries({ queryKey: ["admin-audit"] });
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Unable to purge the audit log"),
  });

  const retention = Number(retentionDays);
  const retentionValid = Number.isFinite(retention) && retention >= 7 && retention <= 3650;

  const audit = useQuery({
    queryKey: ["admin-audit", page, event, actor],
    queryFn: async () => api.admin.audit({ page, per_page: 25, event, actor }),
  });

  const list = audit.data?.data ?? [];
  const meta = audit.data?.meta;

  const exportCsv = () => {
    const link = document.createElement("a");
    link.href = api.admin.auditExportUrl({ event, actor });
    link.rel = "noreferrer";
    document.body.append(link);
    link.click();
    link.remove();
  };

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Audit log"
        description="Immutable records of administrative and server events, with actor and source address."
        actions={
          <>
            {isRoot ? (
              <Button variant="ghost" size="sm" onClick={() => setPurgeOpen(true)}>
                <Eraser className="h-3.5 w-3.5" /> Purge history
              </Button>
            ) : null}
            <Button variant="secondary" size="sm" onClick={exportCsv}>
              <Download className="h-3.5 w-3.5" /> Export CSV
            </Button>
          </>
        }
      />

      <Card>
        <div className="flex flex-col gap-2 border-b border-neutral-900 p-3 sm:flex-row sm:items-center">
          <SearchField
            value={event}
            onChange={(value) => {
              setEvent(value);
              setPage(1);
            }}
            placeholder="Filter by event (e.g. server.suspended)…"
            className="w-full sm:max-w-sm"
          />
          <SearchField
            value={actor}
            onChange={(value) => {
              setActor(value);
              setPage(1);
            }}
            placeholder="Filter by actor…"
            className="w-full sm:max-w-xs"
          />
          <span className="text-[10px] text-neutral-600">Select a row for full metadata.</span>
        </div>

        {audit.isLoading ? (
          <LoadingTable rows={8} columns={5} />
        ) : audit.error ? (
          <div className="p-3">
            <ErrorNotice
              message={audit.error instanceof Error ? audit.error.message : "Unable to load audit log"}
            />
          </div>
        ) : list.length === 0 ? (
          <EmptyState
            icon={<ScrollText className="h-7 w-7" />}
            title="No audit entries"
            description="Administrative actions and server lifecycle events appear here as they happen."
          />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>When</TableHead>
                <TableHead>Actor</TableHead>
                <TableHead>Event</TableHead>
                <TableHead>Target</TableHead>
                <TableHead>IP</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((entry) => (
                <TableRow
                  key={entry.id}
                  className="cursor-pointer"
                  onClick={() => setSelected(entry)}
                  title="View metadata"
                >
                  <TableCell>
                    <div className="text-[11.5px] text-neutral-300">{formatRelative(entry.created_at)}</div>
                    <div className="text-[10px] text-neutral-600">{formatDateTime(entry.created_at)}</div>
                  </TableCell>
                  <TableCell>
                    <span className="text-[11.5px] text-neutral-300">{entry.actor_name || "system"}</span>
                  </TableCell>
                  <TableCell>
                    <Badge variant="outline" className="normal-case tracking-normal">
                      {entry.event}
                    </Badge>
                  </TableCell>
                  <TableCell>
                    <div className="text-[11px] text-neutral-400">{entry.target_type || "—"}</div>
                    <div className="max-w-[180px] truncate font-mono text-[9.5px] text-neutral-700">
                      {entry.target_id || "—"}
                    </div>
                  </TableCell>
                  <TableCell>
                    <span className="font-mono text-[10.5px] text-neutral-500">{entry.ip || "—"}</span>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}

        {meta ? <Pagination page={meta.page} pages={meta.pages} total={meta.total} onPage={setPage} /> : null}
      </Card>

      <Dialog open={purgeOpen} onOpenChange={setPurgeOpen}>
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>Purge audit history</DialogTitle>
            <DialogDescription>
              Permanently delete entries older than the retention window. The purge itself is
              recorded as an audit event.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-1.5">
            <Label htmlFor="retention-days">Keep the last</Label>
            <div className="flex items-center gap-2">
              <Input
                id="retention-days"
                type="number"
                min={7}
                max={3650}
                value={retentionDays}
                onChange={(event) => setRetentionDays(event.target.value)}
                className="h-8 w-24 text-xs"
              />
              <span className="text-[11px] text-neutral-500">days of history</span>
            </div>
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setPurgeOpen(false)}>
              Cancel
            </Button>
            <ConfirmDialog
              title="Confirm purge"
              description={`Delete every audit entry older than ${retentionValid ? retention : "?"} days. This cannot be undone.`}
              confirmLabel="Purge entries"
              pending={purge.isPending}
              onConfirm={() => purge.mutate(retention)}
              trigger={<Button disabled={!retentionValid}>
                <Eraser className="h-3.5 w-3.5" /> Purge
              </Button>}
            />
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={selected !== null} onOpenChange={(open) => !open && setSelected(null)}>
        <DialogContent className="max-h-[90vh] max-w-xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{selected?.event}</DialogTitle>
            <DialogDescription>
              {selected?.actor_name || "system"} · {selected ? formatDateTime(selected.created_at) : ""}
            </DialogDescription>
          </DialogHeader>
          {selected ? (
            <div className="space-y-3">
              <div className="grid grid-cols-2 gap-2">
                <Detail label="Target type" value={selected.target_type || "—"} />
                <Detail label="Target ID" value={selected.target_id || "—"} />
                <Detail label="Actor ID" value={selected.actor_id || "—"} />
                <Detail label="Source IP" value={selected.ip || "—"} />
              </div>
              <div className="space-y-1.5">
                <div className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">Metadata</div>
                <pre className="max-h-72 overflow-auto rounded border border-neutral-800 bg-neutral-950/60 p-3 font-mono text-[11px] leading-relaxed text-neutral-300">
                  {JSON.stringify(selected.metadata ?? {}, null, 2)}
                </pre>
              </div>
            </div>
          ) : null}
        </DialogContent>
      </Dialog>
    </div>
  );
}

function Detail({ label, value }: { label: string; value: string }) {
  return (
    <div className="min-w-0 rounded border border-neutral-900 px-2.5 py-2">
      <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">{label}</div>
      <div className="truncate font-mono text-[10.5px] text-neutral-300">{value}</div>
    </div>
  );
}
