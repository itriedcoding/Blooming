import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Network, Plus, RefreshCw, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { serverAddress } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Badge } from "@/components/ui/badge";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  ConfirmDialog,
  CopyButton,
  EmptyState,
  ErrorNotice,
  LoadingTable,
} from "@/components/common";
import { useServer } from "./layout";

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "The network request failed.";
}

export default function NetworkPage() {
  const { server, can } = useServer();
  const uuid = server.uuid;
  const queryClient = useQueryClient();
  const [allocationId, setAllocationId] = useState("");

  const allocations = useQuery({
    queryKey: ["allocations", uuid],
    queryFn: async () => (await api.client.allocations(uuid)).data,
    enabled: Boolean(uuid),
  });

  const sftp = useQuery({
    queryKey: ["sftp", uuid],
    queryFn: async () => (await api.client.sftp(uuid)).data,
    enabled: Boolean(uuid) && can("file.sftp"),
    retry: false,
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["allocations", uuid] });
    void queryClient.invalidateQueries({ queryKey: ["server", uuid] });
  };

  const assign = useMutation({
    mutationFn: () => api.client.assignAllocation(uuid, allocationId),
    onSuccess: () => {
      toast.success("Allocation assigned");
      setAllocationId("");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const release = useMutation({
    mutationFn: (id: string) => api.client.releaseAllocation(uuid, id),
    onSuccess: () => {
      toast.success("Allocation released");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const assigned = allocations.data?.assigned ?? [];
  const available = allocations.data?.available ?? [];
  const command = sftp.data
    ? `sftp -P ${sftp.data.port} ${sftp.data.username}@${sftp.data.host}`
    : "";

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-end justify-between gap-2">
        <div>
          <h2 className="text-sm font-medium text-neutral-100">Network</h2>
          <p className="mt-0.5 text-xs text-neutral-500">
            {assigned.length} allocation{assigned.length === 1 ? "" : "s"} assigned on {server.node.name}.
          </p>
        </div>
        <Button
          variant="ghost"
          size="sm"
          onClick={() => {
            void queryClient.invalidateQueries({ queryKey: ["allocations", uuid] });
            void queryClient.invalidateQueries({ queryKey: ["sftp", uuid] });
          }}
        >
          <RefreshCw className="h-3.5 w-3.5" /> Refresh
        </Button>
      </div>

      <Card>
        <CardHeader>
          <CardTitle>Assigned allocations</CardTitle>
          <CardDescription>
            Players connect on these addresses. The primary allocation supplies the default port.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-2">
          {allocations.isLoading ? (
            <LoadingTable rows={3} columns={3} />
          ) : allocations.isError ? (
            <ErrorNotice message={errorMessage(allocations.error)} />
          ) : assigned.length === 0 ? (
            <EmptyState
              icon={<Network className="h-7 w-7" />}
              title="No allocations"
              description="An allocation is required before the server can accept connections."
            />
          ) : (
            assigned.map((allocation) => (
              <div
                key={allocation.id}
                className="flex flex-wrap items-center justify-between gap-3 rounded border border-neutral-900 px-3 py-2.5"
              >
                <div className="flex items-center gap-3">
                  <span className="font-mono text-[13px] text-neutral-200">
                    {serverAddress(allocation.ip, allocation.port)}
                  </span>
                  {allocation.alias ? (
                    <span className="text-[11px] text-neutral-600">{allocation.alias}</span>
                  ) : null}
                  {allocation.primary ? <Badge variant="default">Primary</Badge> : null}
                </div>
                <div className="flex items-center gap-2">
                  <CopyButton
                    value={serverAddress(allocation.ip, allocation.port)}
                    label="Copy"
                  />
                  {!allocation.primary && can("allocation.delete") ? (
                    <ConfirmDialog
                      title="Release allocation"
                      description={`Release ${serverAddress(allocation.ip, allocation.port)} back to the node?`}
                      confirmLabel="Release"
                      pending={release.isPending}
                      onConfirm={() => release.mutate(allocation.id)}
                      trigger={
                        <Button variant="ghost" size="icon-sm" aria-label="Release allocation">
                          <Trash2 className="h-3.5 w-3.5" />
                        </Button>
                      }
                    />
                  ) : null}
                </div>
              </div>
            ))
          )}
        </CardContent>
      </Card>

      {can("allocation.create") ? (
        <Card>
          <CardHeader>
            <CardTitle>Add an allocation</CardTitle>
            <CardDescription>
              Free ports are reserved on the same node. Ports in use by other servers are not listed.
            </CardDescription>
          </CardHeader>
          <CardContent>
            {available.length === 0 ? (
              <p className="text-xs text-neutral-600">
                No free allocations remain on this node. Ask an administrator to create more.
              </p>
            ) : (
              <div className="flex flex-col gap-2 sm:flex-row">
                <Select value={allocationId} onValueChange={setAllocationId}>
                  <SelectTrigger className="max-w-sm">
                    <SelectValue placeholder="Select a free allocation" />
                  </SelectTrigger>
                  <SelectContent>
                    {available.map((allocation) => (
                      <SelectItem key={allocation.id} value={allocation.id}>
                        <span className="font-mono text-xs">
                          {serverAddress(allocation.ip, allocation.port)}
                        </span>
                        {allocation.alias ? (
                          <span className="ml-2 text-neutral-600">{allocation.alias}</span>
                        ) : null}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
                <Button
                  size="sm"
                  className="sm:self-center"
                  disabled={!allocationId || assign.isPending}
                  onClick={() => assign.mutate()}
                >
                  <Plus className="h-3.5 w-3.5" /> Assign
                </Button>
              </div>
            )}
          </CardContent>
        </Card>
      ) : null}

      {can("file.sftp") ? (
        <Card>
          <CardHeader>
            <CardTitle>SFTP access</CardTitle>
            <CardDescription>Transfer server files with any SFTP client.</CardDescription>
          </CardHeader>
          <CardContent className="space-y-3">
            {sftp.isError ? (
              <ErrorNotice message={errorMessage(sftp.error)} />
            ) : sftp.isLoading || !sftp.data ? (
              <LoadingTable rows={2} columns={3} />
            ) : (
              <>
                <div className="grid gap-3 sm:grid-cols-3">
                  <div>
                    <div className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">Host</div>
                    <div className="mt-1 font-mono text-xs text-neutral-200">{sftp.data.host}</div>
                  </div>
                  <div>
                    <div className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">Port</div>
                    <div className="mt-1 font-mono text-xs text-neutral-200">{sftp.data.port}</div>
                  </div>
                  <div>
                    <div className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">Username</div>
                    <div className="mt-1 font-mono text-xs text-neutral-200">{sftp.data.username}</div>
                  </div>
                </div>
                <div className="flex flex-wrap items-center gap-2 rounded border border-neutral-900 bg-neutral-950/60 px-3 py-2">
                  <code className="min-w-0 flex-1 truncate font-mono text-[11px] text-neutral-400">{command}</code>
                  <CopyButton value={command} label="Copy command" />
                </div>
                <p className="text-[10px] leading-relaxed text-neutral-600">{sftp.data.note}</p>
              </>
            )}
          </CardContent>
        </Card>
      ) : null}
    </div>
  );
}
