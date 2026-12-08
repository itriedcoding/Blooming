import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { KeyRound, Plus, Trash2 } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError, type InviteCode } from "@/lib/api";
import { formatDateTime, formatRelative } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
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
  CopyButton,
  EmptyState,
  ErrorNotice,
  LoadingTable,
  PageHeader,
  Spinner,
} from "@/components/common";

function message(error: unknown, fallback: string): string {
  return error instanceof ApiError ? error.message : fallback;
}

function status(invite: InviteCode): { label: string; variant: "success" | "danger" | "warning" } {
  if (invite.expired) return { label: "Expired", variant: "danger" };
  if (invite.exhausted) return { label: "Used up", variant: "warning" };
  return { label: "Active", variant: "success" };
}

export default function AdminInvitesPage() {
  const queryClient = useQueryClient();
  const [createOpen, setCreateOpen] = useState(false);
  const [code, setCode] = useState("");
  const [maxUses, setMaxUses] = useState("");
  const [expiresDays, setExpiresDays] = useState("");

  const invites = useQuery({
    queryKey: ["admin-invites"],
    queryFn: async () => (await api.admin.invites()).data,
  });

  const invalidate = () => void queryClient.invalidateQueries({ queryKey: ["admin-invites"] });

  const create = useMutation({
    mutationFn: () =>
      api.admin.createInvite({
        code: code.trim() || undefined,
        max_uses: maxUses.trim() ? Number(maxUses) : undefined,
        expires_in_days: expiresDays.trim() ? Number(expiresDays) : undefined,
      }),
    onSuccess: (result) => {
      toast.success(`Invite code ${result.data.code} created`);
      setCreateOpen(false);
      setCode("");
      setMaxUses("");
      setExpiresDays("");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to create invite code")),
  });

  const remove = useMutation({
    mutationFn: (id: string) => api.admin.deleteInvite(id),
    onSuccess: () => {
      toast.success("Invite code deleted");
      invalidate();
    },
    onError: (error) => toast.error(message(error, "Unable to delete invite code")),
  });

  const list = invites.data ?? [];

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Invite codes"
        description="Codes that let new users register while public registration is closed. A code can be limited by uses and expiry."
        actions={
          <Button size="sm" onClick={() => setCreateOpen(true)}>
            <Plus className="h-3.5 w-3.5" /> New invite code
          </Button>
        }
      />

      <Card>
        {invites.isLoading ? (
          <LoadingTable rows={4} columns={5} />
        ) : invites.error ? (
          <div className="p-3">
            <ErrorNotice message={message(invites.error, "Unable to load invite codes")} />
          </div>
        ) : list.length === 0 ? (
          <EmptyState
            icon={<KeyRound className="h-7 w-7" />}
            title="No invite codes"
            description="Create a code and share it with someone who should be able to register."
          />
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>Code</TableHead>
                <TableHead>Status</TableHead>
                <TableHead>Uses</TableHead>
                <TableHead>Expires</TableHead>
                <TableHead>Created by</TableHead>
                <TableHead className="text-right">Actions</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((invite) => {
                const state = status(invite);
                return (
                  <TableRow key={invite.id}>
                    <TableCell>
                      <div className="flex items-center gap-2">
                        <code className="font-mono text-[12px] text-neutral-100">{invite.code}</code>
                        <CopyButton value={invite.code} label="Copy" />
                      </div>
                      <div className="text-[10px] text-neutral-600">
                        created {formatRelative(invite.created_at)}
                      </div>
                    </TableCell>
                    <TableCell>
                      <Badge variant={state.variant}>{state.label}</Badge>
                    </TableCell>
                    <TableCell className="text-[12px] text-neutral-400">
                      {invite.uses} / {invite.max_uses ?? "∞"}
                    </TableCell>
                    <TableCell className="text-[11.5px] text-neutral-400">
                      {invite.expires_at ? formatDateTime(invite.expires_at) : "Never"}
                    </TableCell>
                    <TableCell className="text-[11.5px] text-neutral-400">
                      {invite.created_by ?? "—"}
                    </TableCell>
                    <TableCell>
                      <div className="flex justify-end">
                        <ConfirmDialog
                          title="Delete invite code"
                          description={`Delete ${invite.code}? Anyone holding it will no longer be able to register with it.`}
                          confirmLabel="Delete code"
                          pending={remove.isPending}
                          onConfirm={() => remove.mutate(invite.id)}
                          trigger={
                            <Button variant="ghost" size="icon-sm" aria-label={`Delete ${invite.code}`}>
                              <Trash2 className="h-3.5 w-3.5 text-red-400" />
                            </Button>
                          }
                        />
                      </div>
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        )}
      </Card>

      <Dialog open={createOpen} onOpenChange={setCreateOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Create invite code</DialogTitle>
            <DialogDescription>
              Leave the code blank to generate one automatically. Limits are optional.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-3">
            <div className="space-y-1.5">
              <Label htmlFor="invite-code">Code (optional)</Label>
              <Input
                id="invite-code"
                placeholder="Generated automatically"
                value={code}
                maxLength={64}
                onChange={(event) => setCode(event.target.value)}
              />
            </div>
            <div className="grid grid-cols-2 gap-3">
              <div className="space-y-1.5">
                <Label htmlFor="invite-uses">Max uses (optional)</Label>
                <Input
                  id="invite-uses"
                  type="number"
                  min={1}
                  placeholder="Unlimited"
                  value={maxUses}
                  onChange={(event) => setMaxUses(event.target.value)}
                />
              </div>
              <div className="space-y-1.5">
                <Label htmlFor="invite-expires">Expires in days (optional)</Label>
                <Input
                  id="invite-expires"
                  type="number"
                  min={1}
                  placeholder="Never"
                  value={expiresDays}
                  onChange={(event) => setExpiresDays(event.target.value)}
                />
              </div>
            </div>
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setCreateOpen(false)}>
              Cancel
            </Button>
            <Button disabled={create.isPending} onClick={() => create.mutate()}>
              {create.isPending ? <Spinner /> : <Plus className="h-3.5 w-3.5" />}
              Create code
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
