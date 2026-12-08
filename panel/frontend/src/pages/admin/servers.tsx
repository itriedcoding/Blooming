import { useEffect, useState } from "react";
import { Link, useNavigate, useSearchParams } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowRightLeft,
  Copy,
  ExternalLink,
  Pencil,
  Play,
  Plus,
  Power,
  RefreshCw,
  RotateCw,
  Server as ServerIcon,
  Square,
  StickyNote,
  Trash2,
  Zap,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { formatMegabytes, formatRelative, serverAddress } from "@/lib/utils";
import type { ServerSummary } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Checkbox } from "@/components/ui/checkbox";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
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
  Spinner,
  StatusBadge,
} from "@/components/common";

const statuses = ["running", "starting", "stopping", "offline", "installing", "suspended"];

function message(error: unknown, fallback: string): string {
  return error instanceof ApiError ? error.message : fallback;
}

interface CreateForm {
  name: string;
  description: string;
  ownerId: string;
  nodeId: string;
  eggId: string;
  allocationId: string;
  memory: string;
  disk: string;
  cpu: string;
  swap: string;
  io: string;
  pids: string;
  backups: string;
}

const emptyCreate: CreateForm = {
  name: "",
  description: "",
  ownerId: "",
  nodeId: "",
  eggId: "",
  allocationId: "",
  memory: "1024",
  disk: "5120",
  cpu: "100",
  swap: "0",
  io: "500",
  pids: "256",
  backups: "3",
};

export default function AdminServersPage() {
  const queryClient = useQueryClient();
  const navigate = useNavigate();
  const [params, setParams] = useSearchParams();

  const ownerFilter = params.get("owner") ?? "";
  const nodeFilter = params.get("node_id") ?? "";
  const statusFilter = params.get("status") ?? "";
  const newParam = params.get("new") === "1";

  const [page, setPage] = useState(1);
  const [search, setSearch] = useState("");
  const [createOpen, setCreateOpen] = useState(false);
  const [form, setForm] = useState<CreateForm>(emptyCreate);
  const [editing, setEditing] = useState<ServerSummary | null>(null);
  const [editForm, setEditForm] = useState({ memory: "", disk: "", cpu: "", swap: "", io: "", pids: "", backups: "" });
  const [transferring, setTransferring] = useState<ServerSummary | null>(null);
  const [transferNode, setTransferNode] = useState("");
  const [transferAllocation, setTransferAllocation] = useState("");
  const [cloneTarget, setCloneTarget] = useState<ServerSummary | null>(null);
  const [cloneName, setCloneName] = useState("");
  const [selected, setSelected] = useState<string[]>([]);
  const [suspendTarget, setSuspendTarget] = useState<ServerSummary | null>(null);
  const [suspendReason, setSuspendReason] = useState("");
  const [notesTarget, setNotesTarget] = useState<ServerSummary | null>(null);
  const [notesDraft, setNotesDraft] = useState<string | null>(null);

  const notesQuery = useQuery({
    queryKey: ["server-notes", notesTarget?.uuid],
    queryFn: async () => (await api.client.notes(notesTarget?.uuid ?? "")).data,
    enabled: Boolean(notesTarget),
  });

  const saveNotes = useMutation({
    mutationFn: () =>
      api.admin.updateAdminNotes(notesTarget?.uuid ?? "", notesDraft ?? ""),
    onSuccess: () => {
      toast.success("Administrator note saved");
      setNotesTarget(null);
      setNotesDraft(null);
      void queryClient.invalidateQueries({ queryKey: ["server-notes"] });
    },
    onError: (error) => toast.error(message(error, "Unable to save note")),
  });

  const setParam = (key: string, value: string) => {
    const next = new URLSearchParams(params);
    if (value) next.set(key, value);
    else next.delete(key);
    setParams(next, { replace: true });
    setPage(1);
  };

  useEffect(() => {
    if (newParam) setCreateOpen(true);
  }, [newParam]);

  useEffect(() => {
    setSelected([]);
  }, [page, search, nodeFilter, ownerFilter, statusFilter]);

  const closeCreate = () => {
    setCreateOpen(false);
    setForm(emptyCreate);
    if (params.get("new")) {
      const next = new URLSearchParams(params);
      next.delete("new");
      setParams(next, { replace: true });
    }
  };

  const servers = useQuery({
    queryKey: ["admin-servers", page, search, nodeFilter, ownerFilter, statusFilter],
    queryFn: async () =>
      api.admin.servers({
        page,
        per_page: 20,
        search,
        node_id: nodeFilter || undefined,
        owner_id: ownerFilter || undefined,
        status: statusFilter || undefined,
      }),
  });

  const nodes = useQuery({
    queryKey: ["admin-nodes"],
    queryFn: async () => (await api.admin.nodes()).data,
  });

  const users = useQuery({
    queryKey: ["admin-users-all"],
    queryFn: async () => (await api.admin.users({ per_page: 100 })).data,
  });

  const eggs = useQuery({
    queryKey: ["admin-eggs-all"],
    queryFn: async () => (await api.admin.eggs({ per_page: 100 })).data,
    enabled: createOpen,
  });

  const allocations = useQuery({
    queryKey: ["admin-allocations-free", form.nodeId],
    queryFn: async () =>
      (await api.admin.allocations(form.nodeId, { free: true, per_page: 100 })).data,
    enabled: createOpen && Boolean(form.nodeId),
  });

  const transferAllocations = useQuery({
    queryKey: ["admin-allocations-free", transferNode],
    queryFn: async () =>
      (await api.admin.allocations(transferNode, { free: true, per_page: 100 })).data,
    enabled: Boolean(transferNode),
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["admin-servers"] });
    void queryClient.invalidateQueries({ queryKey: ["admin-stats"] });
    void queryClient.invalidateQueries({ queryKey: ["servers"] });
  };

  const createServer = useMutation({
    mutationFn: () =>
      api.admin.createServer({
        name: form.name.trim(),
        description: form.description.trim(),
        owner_id: form.ownerId,
        node_id: form.nodeId,
        egg_id: form.eggId,
        allocation_id: form.allocationId || undefined,
        memory_mb: Number(form.memory),
        disk_mb: Number(form.disk),
        cpu_percent: Number(form.cpu),
        swap_mb: Number(form.swap) || 0,
        io_weight: Number(form.io) || 500,
        pids_limit: Number(form.pids) || 256,
        backup_limit: Number(form.backups) || 0,
      }),
    onSuccess: (result) => {
      toast.success("Server created; installation queued");
      invalidate();
      closeCreate();
      navigate(`/servers/${result.data.uuid}`);
    },
    onError: (error) => toast.error(message(error, "Unable to create server")),
  });

  const updateServer = useMutation({
    mutationFn: () => {
      if (!editing) throw new Error("No server selected");
      return api.admin.updateServer(editing.uuid, {
        memory_mb: Number(editForm.memory),
        disk_mb: Number(editForm.disk),
        cpu_percent: Number(editForm.cpu),
        swap_mb: Number(editForm.swap) || 0,
        io_weight: Number(editForm.io) || 500,
        pids_limit: Number(editForm.pids) || 256,
        backup_limit: Number(editForm.backups) || 0,
      });
    },
    onSuccess: (result) => {
      const sync = result.meta?.node_sync;
      if (sync && sync !== "ok") toast.warning(`Saved, but node sync failed: ${sync}`);
      else toast.success("Server limits updated");
      setEditing(null);
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to update server")),
  });

  const suspend = useMutation({
    mutationFn: ({ server, reason }: { server: ServerSummary; reason?: string }) =>
      server.suspended
        ? api.admin.unsuspend(server.uuid)
        : api.admin.suspend(server.uuid, reason),
    onSuccess: (_result, { server }) => {
      toast.success(server.suspended ? "Server unsuspended" : "Server suspended");
      setSuspendTarget(null);
      setSuspendReason("");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to change suspension")),
  });

  const reinstall = useMutation({
    mutationFn: (uuid: string) => api.admin.reinstall(uuid),
    onSuccess: () => {
      toast.success("Reinstall queued");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to reinstall server")),
  });

  const transfer = useMutation({
    mutationFn: () => {
      if (!transferring) throw new Error("No server selected");
      return api.admin.transfer(transferring.uuid, {
        node_id: transferNode,
        allocation_id: transferAllocation,
      });
    },
    onSuccess: () => {
      toast.success("Transfer queued");
      setTransferring(null);
      setTransferNode("");
      setTransferAllocation("");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to start transfer")),
  });

  const remove = useMutation({
    mutationFn: (uuid: string) => api.admin.deleteServer(uuid),
    onSuccess: () => {
      toast.success("Server deleted");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to delete server")),
  });

  const cloneServer = useMutation({
    mutationFn: () => {
      if (!cloneTarget) throw new Error("No server selected");
      return api.admin.cloneServer(cloneTarget.uuid, {
        name: cloneName.trim() || undefined,
      });
    },
    onSuccess: (result) => {
      toast.success("Server cloned; installation queued");
      setCloneTarget(null);
      setCloneName("");
      invalidate();
      navigate(`/servers/${result.data.uuid}`);
    },
    onError: (error) => toast.error(message(error, "Unable to clone server")),
  });

  const bulkSuspend = useMutation({
    mutationFn: async ({ uuids, suspended }: { uuids: string[]; suspended: boolean }) => {
      const result = suspended
        ? await api.admin.bulkSuspend(uuids)
        : await api.admin.bulkUnsuspend(uuids);
      return { ...result.data, suspended };
    },
    onSuccess: ({ succeeded, failed, suspended }) => {
      if (succeeded > 0) {
        toast.success(
          `${suspended ? "Suspended" : "Unsuspended"} ${succeeded} server${succeeded === 1 ? "" : "s"}`,
        );
      }
      if (failed > 0) {
        toast.error(`${failed} server${failed === 1 ? "" : "s"} could not be updated`);
      }
      setSelected([]);
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Bulk suspension failed")),
  });

  const bulkDelete = useMutation({
    mutationFn: (uuids: string[]) => api.admin.bulkDelete(uuids),
    onSuccess: (result) => {
      const { succeeded, failed } = result.data;
      if (succeeded > 0) {
        toast.success(`Deleted ${succeeded} server${succeeded === 1 ? "" : "s"}`);
      }
      if (failed > 0) {
        toast.error(`${failed} server${failed === 1 ? "" : "s"} could not be deleted`);
      }
      setSelected([]);
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Bulk delete failed")),
  });

  const bulkReinstall = useMutation({
    mutationFn: async (targets: ServerSummary[]) => {
      const failed: string[] = [];
      let succeeded = 0;
      for (const target of targets) {
        try {
          await api.admin.reinstall(target.uuid);
          succeeded += 1;
        } catch (error) {
          failed.push(`${target.name}: ${message(error, "failed")}`);
        }
      }
      return { succeeded, failed };
    },
    onSuccess: ({ succeeded, failed }) => {
      if (succeeded > 0) {
        toast.success(`Reinstall queued for ${succeeded} server${succeeded === 1 ? "" : "s"}`);
      }
      if (failed.length > 0) {
        toast.error(`${failed.length} server${failed.length === 1 ? "" : "s"} could not be reinstalled`, {
          description: failed.slice(0, 3).join(" · "),
        });
      }
      setSelected([]);
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Bulk reinstall failed")),
  });

  const bulkPower = useMutation({
    mutationFn: ({ action, uuids }: { action: "start" | "stop" | "restart" | "kill"; uuids: string[] }) =>
      api.admin.bulkPower(action, uuids),
    onSuccess: (result) => {
      const { action, succeeded, failed } = result.data;
      if (succeeded.length > 0) {
        toast.success(`${action} sent to ${succeeded.length} server${succeeded.length === 1 ? "" : "s"}`);
      }
      if (failed.length > 0) {
        const details = failed
          .slice(0, 3)
          .map((entry) => `${entry.name ?? entry.uuid}: ${entry.error}`)
          .join(" · ");
        toast.error(`${failed.length} server${failed.length === 1 ? "" : "s"} did not accept ${action}`, {
          description: details,
        });
      }
      setSelected([]);
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Bulk power action failed")),
  });

  const list = servers.data?.data ?? [];
  const meta = servers.data?.meta;
  const nodeList = nodes.data ?? [];
  const ownerList = users.data ?? [];
  const allocationList = allocations.data ?? [];
  const allSelected = list.length > 0 && list.every((server) => selected.includes(server.uuid));
  const someSelected = list.some((server) => selected.includes(server.uuid));
  const selectedServers = list.filter((server) => selected.includes(server.uuid));
  const bulkActions: {
    action: "start" | "stop" | "restart" | "kill";
    label: string;
    icon: typeof Play;
    destructive: boolean;
  }[] = [
    { action: "start", label: "Start", icon: Play, destructive: false },
    { action: "restart", label: "Restart", icon: RotateCw, destructive: false },
    { action: "stop", label: "Stop", icon: Square, destructive: true },
    { action: "kill", label: "Kill", icon: Zap, destructive: true },
  ];

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Servers"
        description="Every server on the fleet, with build limits, ownership and lifecycle controls."
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <Plus className="h-3.5 w-3.5" /> New server
          </Button>
        }
      />

      <Card>
        <div className="flex flex-col gap-2 border-b border-neutral-900 p-3 lg:flex-row lg:items-center">
          <SearchField
            value={search}
            onChange={(value) => {
              setSearch(value);
              setPage(1);
            }}
            placeholder="Search name, UUID, owner…"
            className="w-full lg:max-w-xs"
          />
          <div className="grid flex-1 grid-cols-3 gap-2">
            <Select
              value={nodeFilter || "all"}
              onValueChange={(value) => setParam("node_id", value === "all" ? "" : value)}
            >
              <SelectTrigger className="h-8 text-xs">
                <SelectValue placeholder="All nodes" />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="all">All nodes</SelectItem>
                {nodeList.map((node) => (
                  <SelectItem key={node.id} value={node.id}>
                    {node.name}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <Select
              value={statusFilter || "all"}
              onValueChange={(value) => setParam("status", value === "all" ? "" : value)}
            >
              <SelectTrigger className="h-8 text-xs">
                <SelectValue placeholder="Any status" />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="all">Any status</SelectItem>
                {statuses.map((status) => (
                  <SelectItem key={status} value={status}>
                    {status}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
            <Select
              value={ownerFilter || "all"}
              onValueChange={(value) => setParam("owner", value === "all" ? "" : value)}
            >
              <SelectTrigger className="h-8 text-xs">
                <SelectValue placeholder="All owners" />
              </SelectTrigger>
              <SelectContent>
                <SelectItem value="all">All owners</SelectItem>
                {ownerList.map((user) => (
                  <SelectItem key={user.id} value={user.id}>
                    {user.username}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
        </div>

        {selected.length > 0 ? (
          <div className="flex flex-wrap items-center gap-2 border-b border-neutral-900 bg-neutral-950/60 px-3 py-2">
            <span className="mr-1 text-[11px] text-neutral-400">
              {selected.length} selected
            </span>
            {bulkActions.map(({ action, label, icon: Icon, destructive }) => (
              <ConfirmDialog
                key={action}
                title={`${label} selected servers`}
                description={`Send ${label.toLowerCase()} to ${selected.length} selected server${selected.length === 1 ? "" : "s"}? Servers that are suspended, still installing or on a maintenance node are skipped.`}
                confirmLabel={label}
                destructive={destructive}
                pending={bulkPower.isPending}
                onConfirm={() => bulkPower.mutate({ action, uuids: selected })}
                trigger={
                  <Button variant="secondary" size="sm" className="h-7 px-2 text-[10.5px]" disabled={bulkPower.isPending}>
                    <Icon className="h-3 w-3" />
                    {label}
                  </Button>
                }
              />
            ))}
            <ConfirmDialog
              title="Suspend selected servers"
              description={`Suspend ${selected.length} selected server${selected.length === 1 ? "" : "s"}? Players will be disconnected and server access will be blocked until unsuspended.`}
              confirmLabel="Suspend"
              destructive
              pending={bulkSuspend.isPending}
              onConfirm={() => bulkSuspend.mutate({ uuids: selected, suspended: true })}
              trigger={
                <Button
                  variant="secondary"
                  size="sm"
                  className="h-7 px-2 text-[10.5px]"
                  disabled={bulkSuspend.isPending}
                >
                  <Power className="h-3 w-3" />
                  Suspend
                </Button>
              }
            />
            <Button
              variant="secondary"
              size="sm"
              className="h-7 px-2 text-[10.5px]"
              disabled={bulkSuspend.isPending}
              onClick={() => bulkSuspend.mutate({ uuids: selected, suspended: false })}
            >
              <Power className="h-3 w-3" />
              Unsuspend
            </Button>
            <ConfirmDialog
              title="Delete selected servers"
              description={`Delete ${selected.length} selected server${selected.length === 1 ? "" : "s"}? Containers and their data on the nodes will be removed. This cannot be undone.`}
              confirmLabel="Delete servers"
              destructive
              pending={bulkDelete.isPending}
              onConfirm={() => bulkDelete.mutate(selected)}
              trigger={
                <Button
                  variant="secondary"
                  size="sm"
                  className="h-7 px-2 text-[10.5px]"
                  disabled={bulkDelete.isPending}
                >
                  <Trash2 className="h-3 w-3" />
                  Delete
                </Button>
              }
            />
            <ConfirmDialog
              title="Reinstall selected servers"
              description={`Reinstall ${selected.length} selected server${selected.length === 1 ? "" : "s"}? The install script runs again and existing server files may be replaced depending on the egg.`}
              confirmLabel="Reinstall"
              destructive
              pending={bulkReinstall.isPending}
              onConfirm={() => bulkReinstall.mutate(selectedServers)}
              trigger={
                <Button
                  variant="secondary"
                  size="sm"
                  className="h-7 px-2 text-[10.5px]"
                  disabled={bulkReinstall.isPending}
                >
                  <RefreshCw className="h-3 w-3" />
                  Reinstall
                </Button>
              }
            />
            <Button
              variant="ghost"
              size="sm"
              className="h-7 px-2 text-[10.5px] text-neutral-500"
              onClick={() => setSelected([])}
            >
              Clear
            </Button>
          </div>
        ) : null}

        {servers.isLoading ? (
          <LoadingTable rows={7} columns={5} />
        ) : servers.error ? (
          <div className="p-3">
            <ErrorNotice message={message(servers.error, "Unable to load servers")} />
          </div>
        ) : list.length === 0 ? (
          <EmptyState
            icon={<ServerIcon className="h-7 w-7" />}
            title="No servers match"
            description="Adjust the filters or create a new server."
            action={
              <Button size="sm" onClick={() => setCreateOpen(true)}>
                <Plus className="h-3.5 w-3.5" /> New server
              </Button>
            }
          />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead className="w-8 pr-0">
                  <Checkbox
                    checked={allSelected ? true : someSelected ? "indeterminate" : false}
                    onCheckedChange={(checked) =>
                      setSelected(checked ? list.map((server) => server.uuid) : [])
                    }
                    aria-label="Select all servers on this page"
                  />
                </TableHead>
                <TableHead>Server</TableHead>
                <TableHead>Owner</TableHead>
                <TableHead>Node</TableHead>
                <TableHead>Allocation</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Limits</TableHead>
                <TableHead className="text-right">Actions</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((server) => (
                <TableRow key={server.uuid}>
                  <TableCell className="w-8 pr-0">
                    <Checkbox
                      checked={selected.includes(server.uuid)}
                      onCheckedChange={(checked) =>
                        setSelected((current) =>
                          checked
                            ? Array.from(new Set([...current, server.uuid]))
                            : current.filter((uuid) => uuid !== server.uuid),
                        )
                      }
                      aria-label={`Select ${server.name}`}
                    />
                  </TableCell>
                  <TableCell>
                    <Link
                      to={`/servers/${server.uuid}`}
                      className="block max-w-[200px] truncate text-[12.5px] font-medium text-neutral-100 hover:underline"
                    >
                      {server.name}
                    </Link>
                    <div className="font-mono text-[10px] text-neutral-600">{server.uuid_short}</div>
                  </TableCell>
                  <TableCell>
                    <div className="text-[11.5px] text-neutral-300">{server.owner.username}</div>
                    <div className="text-[10px] text-neutral-600">{server.owner.email}</div>
                  </TableCell>
                  <TableCell>
                    <div className="text-[11.5px] text-neutral-300">{server.node.name}</div>
                    <div className="text-[10px] text-neutral-600">{server.egg.name}</div>
                  </TableCell>
                  <TableCell>
                    <span className="font-mono text-[11px] text-neutral-400">
                      {serverAddress(server.allocation.ip, server.allocation.port)}
                    </span>
                  </TableCell>
                  <TableCell>
                    <div className="flex flex-col items-start gap-1">
                      <StatusBadge status={server.suspended ? "suspended" : server.status} />
                      {server.install_status !== "success" ? (
                        <Badge
                          variant={
                            server.install_status === "failed"
                              ? "danger"
                              : server.install_status === "installing"
                                ? "info"
                                : "warning"
                          }
                        >
                          install {server.install_status}
                        </Badge>
                      ) : null}
                      {server.created_at ? (
                        <span className="text-[9px] text-neutral-700">{formatRelative(server.created_at)}</span>
                      ) : null}
                    </div>
                  </TableCell>
                  <TableCell>
                    <div className="text-[10.5px] leading-relaxed text-neutral-500">
                      <div>
                        {formatMegabytes(server.limits.memory_mb)} memory · {server.limits.cpu_percent}% CPU
                      </div>
                      <div>{formatMegabytes(server.limits.disk_mb)} disk</div>
                    </div>
                  </TableCell>
                  <TableCell>
                    <div className="flex items-center justify-end gap-0.5">
                      <Button variant="ghost" size="icon-sm" title="Open server" onClick={() => navigate(`/servers/${server.uuid}`)}>
                        <ExternalLink className="h-3.5 w-3.5" />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        title="Edit limits"
                        onClick={() => {
                          setEditing(server);
                          setEditForm({
                            memory: String(server.limits.memory_mb),
                            disk: String(server.limits.disk_mb),
                            cpu: String(server.limits.cpu_percent),
                            swap: String(server.limits.swap_mb),
                            io: String(server.limits.io_weight),
                            pids: String(server.limits.pids_limit),
                            backups: String(server.feature_limits.backups),
                          });
                        }}
                      >
                        <Pencil className="h-3.5 w-3.5" />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        title={server.suspended ? "Unsuspend" : "Suspend"}
                        disabled={suspend.isPending}
                        onClick={() => {
                          if (server.suspended) {
                            suspend.mutate({ server });
                          } else {
                            setSuspendReason("");
                            setSuspendTarget(server);
                          }
                        }}
                      >
                        <Power className="h-3.5 w-3.5" />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        title="Administrator notes"
                        onClick={() => {
                          setNotesDraft(null);
                          setNotesTarget(server);
                        }}
                      >
                        <StickyNote className="h-3.5 w-3.5" />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        title="Reinstall"
                        disabled={reinstall.isPending}
                        onClick={() => reinstall.mutate(server.uuid)}
                      >
                        <RefreshCw className="h-3.5 w-3.5" />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        title="Clone configuration"
                        onClick={() => {
                          setCloneTarget(server);
                          setCloneName(`${server.name} copy`);
                        }}
                      >
                        <Copy className="h-3.5 w-3.5" />
                      </Button>
                      <Button
                        variant="ghost"
                        size="icon-sm"
                        title="Transfer"
                        onClick={() => {
                          setTransferring(server);
                          setTransferNode("");
                          setTransferAllocation("");
                        }}
                      >
                        <ArrowRightLeft className="h-3.5 w-3.5" />
                      </Button>
                      <ConfirmDialog
                        title="Delete server"
                        description={`Delete ${server.name}? The container and its data on the node will be removed. This cannot be undone.`}
                        confirmLabel="Delete server"
                        pending={remove.isPending}
                        onConfirm={() => remove.mutate(server.uuid)}
                        trigger={
                          <Button variant="ghost" size="icon-sm" title="Delete" aria-label="Delete server">
                            <Trash2 className="h-3.5 w-3.5 text-red-400" />
                          </Button>
                        }
                      />
                    </div>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}

        {meta ? <Pagination page={meta.page} pages={meta.pages} total={meta.total} onPage={setPage} /> : null}
      </Card>

      <Dialog
        open={suspendTarget !== null}
        onOpenChange={(open) => {
          if (!open) setSuspendTarget(null);
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Suspend {suspendTarget?.name}</DialogTitle>
            <DialogDescription>
              The server is stopped and panel access is blocked until it is unsuspended. The
              reason, when given, is shown to the owner on their dashboard and server page.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-1.5">
            <Label htmlFor="suspend-reason">Reason (optional)</Label>
            <Textarea
              id="suspend-reason"
              value={suspendReason}
              maxLength={500}
              onChange={(event) => setSuspendReason(event.target.value)}
              placeholder="e.g. Abuse report under review — contact support"
              className="min-h-[70px]"
            />
            <p className="text-right text-[10px] text-neutral-700">{suspendReason.length}/500</p>
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setSuspendTarget(null)}>
              Cancel
            </Button>
            <Button
              disabled={suspend.isPending || !suspendTarget}
              onClick={() =>
                suspendTarget &&
                suspend.mutate({ server: suspendTarget, reason: suspendReason.trim() || undefined })
              }
            >
              {suspend.isPending ? <Spinner /> : <Power className="h-3.5 w-3.5" />}
              Suspend server
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={notesTarget !== null}
        onOpenChange={(open) => {
          if (!open) {
            setNotesTarget(null);
            setNotesDraft(null);
          }
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Administrator notes — {notesTarget?.name}</DialogTitle>
            <DialogDescription>
              Only administrators can read this note. The owner&apos;s own notes live on the
              server settings page and are separate.
            </DialogDescription>
          </DialogHeader>
          {notesQuery.isLoading ? (
            <LoadingTable rows={2} columns={1} />
          ) : (
            <Textarea
              value={notesDraft ?? notesQuery.data?.admin_notes ?? ""}
              maxLength={5000}
              rows={5}
              onChange={(event) => setNotesDraft(event.target.value)}
              placeholder="Internal note about this server…"
            />
          )}
          <DialogFooter>
            <Button
              variant="secondary"
              onClick={() => {
                setNotesTarget(null);
                setNotesDraft(null);
              }}
            >
              Cancel
            </Button>
            <Button
              disabled={saveNotes.isPending || notesQuery.isLoading}
              onClick={() => saveNotes.mutate()}
            >
              {saveNotes.isPending ? <Spinner /> : null}
              Save note
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={createOpen}
        onOpenChange={(open) => {
          if (!open) closeCreate();
        }}
      >
        <DialogContent className="max-h-[92vh] max-w-2xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle>Create server</DialogTitle>
            <DialogDescription>
              The server starts installing as soon as it is created. Capacity and owner limits are
              validated against the selected node.
            </DialogDescription>
          </DialogHeader>

          <div className="grid gap-3 sm:grid-cols-2">
            <div className="space-y-1.5 sm:col-span-2">
              <Label htmlFor="server-name">Name</Label>
              <Input
                id="server-name"
                value={form.name}
                onChange={(event) => setForm({ ...form, name: event.target.value })}
                placeholder="Survival SMP"
              />
            </div>
            <div className="space-y-1.5 sm:col-span-2">
              <Label htmlFor="server-desc">Description</Label>
              <Textarea
                id="server-desc"
                value={form.description}
                onChange={(event) => setForm({ ...form, description: event.target.value })}
                placeholder="Optional notes for this server"
                className="min-h-[60px]"
              />
            </div>

            <div className="space-y-1.5">
              <Label>Owner</Label>
              <Select value={form.ownerId} onValueChange={(value) => setForm({ ...form, ownerId: value })}>
                <SelectTrigger>
                  <SelectValue placeholder="Select an account" />
                </SelectTrigger>
                <SelectContent>
                  {ownerList.map((user) => (
                    <SelectItem key={user.id} value={user.id}>
                      {user.username} · {user.server_count ?? 0}/{user.server_limit}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <div className="space-y-1.5">
              <Label>Node</Label>
              <Select
                value={form.nodeId}
                onValueChange={(value) =>
                  setForm({ ...form, nodeId: value, allocationId: "" })
                }
              >
                <SelectTrigger>
                  <SelectValue placeholder="Select a node" />
                </SelectTrigger>
                <SelectContent>
                  {nodeList.map((node) => (
                    <SelectItem key={node.id} value={node.id} disabled={node.maintenance}>
                      {node.name} · {node.online ? "online" : "offline"}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <div className="space-y-1.5">
              <Label>Egg</Label>
              <Select value={form.eggId} onValueChange={(value) => setForm({ ...form, eggId: value })}>
                <SelectTrigger>
                  <SelectValue placeholder="Select an egg" />
                </SelectTrigger>
                <SelectContent>
                  {(eggs.data ?? []).map((egg) => (
                    <SelectItem key={egg.id} value={egg.id}>
                      {egg.name}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <div className="space-y-1.5">
              <Label>Allocation</Label>
              <Select
                value={form.allocationId || "auto"}
                onValueChange={(value) =>
                  setForm({ ...form, allocationId: value === "auto" ? "" : value })
                }
                disabled={!form.nodeId}
              >
                <SelectTrigger>
                  <SelectValue placeholder={form.nodeId ? "First free allocation" : "Select a node first"} />
                </SelectTrigger>
                <SelectContent>
                  <SelectItem value="auto">First free allocation</SelectItem>
                  {allocationList.map((allocation) => (
                    <SelectItem key={allocation.id} value={allocation.id}>
                      {allocation.ip}:{allocation.port}
                      {allocation.alias ? ` (${allocation.alias})` : ""}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>

            <NumberField
              label="Memory (MB)"
              value={form.memory}
              onChange={(value) => setForm({ ...form, memory: value })}
            />
            <NumberField
              label="Disk (MB)"
              value={form.disk}
              onChange={(value) => setForm({ ...form, disk: value })}
            />
            <NumberField
              label="CPU (%)"
              value={form.cpu}
              onChange={(value) => setForm({ ...form, cpu: value })}
            />
            <NumberField
              label="Swap (MB)"
              value={form.swap}
              onChange={(value) => setForm({ ...form, swap: value })}
            />
            <NumberField
              label="IO weight"
              value={form.io}
              onChange={(value) => setForm({ ...form, io: value })}
            />
            <NumberField
              label="PIDs limit"
              value={form.pids}
              onChange={(value) => setForm({ ...form, pids: value })}
            />
            <NumberField
              label="Backup slots"
              value={form.backups}
              onChange={(value) => setForm({ ...form, backups: value })}
            />
          </div>

          {createServer.error ? (
            <ErrorNotice message={message(createServer.error, "Unable to create server")} />
          ) : null}

          <DialogFooter>
            <Button variant="secondary" onClick={closeCreate}>
              Cancel
            </Button>
            <Button
              disabled={
                createServer.isPending ||
                !form.name.trim() ||
                !form.ownerId ||
                !form.nodeId ||
                !form.eggId
              }
              onClick={() => createServer.mutate()}
            >
              {createServer.isPending ? <Spinner className="border-primary-foreground/30 border-t-primary-foreground" /> : null}
              Create &amp; install
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={editing !== null} onOpenChange={(open) => !open && setEditing(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Edit limits · {editing?.name}</DialogTitle>
            <DialogDescription>
              Changes are pushed to the node daemon immediately. The server may need a restart.
            </DialogDescription>
          </DialogHeader>
          <div className="grid grid-cols-2 gap-3">
            <NumberField
              label="Memory (MB)"
              value={editForm.memory}
              onChange={(value) => setEditForm({ ...editForm, memory: value })}
            />
            <NumberField
              label="Disk (MB)"
              value={editForm.disk}
              onChange={(value) => setEditForm({ ...editForm, disk: value })}
            />
            <NumberField
              label="CPU (%)"
              value={editForm.cpu}
              onChange={(value) => setEditForm({ ...editForm, cpu: value })}
            />
            <NumberField
              label="Swap (MB)"
              value={editForm.swap}
              onChange={(value) => setEditForm({ ...editForm, swap: value })}
            />
            <NumberField
              label="IO weight"
              value={editForm.io}
              onChange={(value) => setEditForm({ ...editForm, io: value })}
            />
            <NumberField
              label="PIDs limit"
              value={editForm.pids}
              onChange={(value) => setEditForm({ ...editForm, pids: value })}
            />
            <NumberField
              label="Backup slots"
              value={editForm.backups}
              onChange={(value) => setEditForm({ ...editForm, backups: value })}
            />
          </div>
          {updateServer.error ? (
            <ErrorNotice message={message(updateServer.error, "Unable to update server")} />
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setEditing(null)}>
              Cancel
            </Button>
            <Button disabled={updateServer.isPending} onClick={() => updateServer.mutate()}>
              Save limits
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={cloneTarget !== null}
        onOpenChange={(open) => {
          if (!open) {
            setCloneTarget(null);
            setCloneName("");
          }
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Clone · {cloneTarget?.name}</DialogTitle>
            <DialogDescription>
              Copies the egg, build limits, startup command and environment variables onto the first
              free allocation on the same node. Files, backups, schedules and subusers are not copied.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-1.5">
            <Label htmlFor="clone-name">Name</Label>
            <Input
              id="clone-name"
              value={cloneName}
              onChange={(event) => setCloneName(event.target.value)}
              placeholder="Clone name"
            />
          </div>
          {cloneServer.error ? (
            <ErrorNotice message={message(cloneServer.error, "Unable to clone server")} />
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setCloneTarget(null)}>
              Cancel
            </Button>
            <Button
              disabled={cloneServer.isPending || !cloneName.trim()}
              onClick={() => cloneServer.mutate()}
            >
              {cloneServer.isPending ? <Spinner className="border-primary-foreground/30 border-t-primary-foreground" /> : null}
              Clone &amp; install
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={transferring !== null}
        onOpenChange={(open) => {
          if (!open) {
            setTransferring(null);
            setTransferNode("");
            setTransferAllocation("");
          }
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Transfer · {transferring?.name}</DialogTitle>
            <DialogDescription>
              The server is stopped, archived, moved to the target node and restored. Target capacity
              is validated before the job is queued.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-3">
            <div className="space-y-1.5">
              <Label>Target node</Label>
              <Select
                value={transferNode}
                onValueChange={(value) => {
                  setTransferNode(value);
                  setTransferAllocation("");
                }}
              >
                <SelectTrigger>
                  <SelectValue placeholder="Select a node" />
                </SelectTrigger>
                <SelectContent>
                  {nodeList
                    .filter((node) => node.id !== transferring?.node.id)
                    .map((node) => (
                      <SelectItem key={node.id} value={node.id} disabled={node.maintenance}>
                        {node.name}
                      </SelectItem>
                    ))}
                </SelectContent>
              </Select>
            </div>
            <div className="space-y-1.5">
              <Label>Target allocation</Label>
              <Select
                value={transferAllocation}
                onValueChange={setTransferAllocation}
                disabled={!transferNode}
              >
                <SelectTrigger>
                  <SelectValue placeholder={transferNode ? "Select an allocation" : "Select a node first"} />
                </SelectTrigger>
                <SelectContent>
                  {(transferAllocations.data ?? []).map((allocation) => (
                    <SelectItem key={allocation.id} value={allocation.id}>
                      {allocation.ip}:{allocation.port}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
            </div>
          </div>
          {transfer.error ? <ErrorNotice message={message(transfer.error, "Transfer failed")} /> : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setTransferring(null)}>
              Cancel
            </Button>
            <Button
              disabled={transfer.isPending || !transferNode || !transferAllocation}
              onClick={() => transfer.mutate()}
            >
              Start transfer
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function NumberField({
  label,
  value,
  onChange,
}: {
  label: string;
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <div className="space-y-1.5">
      <Label>{label}</Label>
      <Input
        type="number"
        min={0}
        value={value}
        onChange={(event) => onChange(event.target.value)}
      />
    </div>
  );
}
