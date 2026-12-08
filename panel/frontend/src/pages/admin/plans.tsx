import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Boxes, Pencil, Plus, Trash2, UserCheck } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { systemApi } from "@/lib/features/system";
import type { PlanInput, ResourcePlan } from "@/lib/features/system";
import { formatMegabytes } from "@/lib/utils";
import { useAuthStore } from "@/stores/auth";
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
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  ConfirmDialog,
  EmptyState,
  ErrorNotice,
  LoadingTable,
  PageHeader,
  Spinner,
} from "@/components/common";

interface PlanFormState {
  name: string;
  description: string;
  memory_mb: string;
  disk_mb: string;
  cpu_percent: string;
  server_limit: string;
}

const emptyForm: PlanFormState = {
  name: "",
  description: "",
  memory_mb: "1024",
  disk_mb: "5120",
  cpu_percent: "100",
  server_limit: "5",
};

function fromPlan(plan: ResourcePlan): PlanFormState {
  return {
    name: plan.name,
    description: plan.description,
    memory_mb: String(plan.memory_mb),
    disk_mb: String(plan.disk_mb),
    cpu_percent: String(plan.cpu_percent),
    server_limit: String(plan.server_limit),
  };
}

function toInput(form: PlanFormState): PlanInput {
  return {
    name: form.name.trim(),
    description: form.description.trim(),
    memory_mb: Math.max(0, Number(form.memory_mb) || 0),
    disk_mb: Math.max(0, Number(form.disk_mb) || 0),
    cpu_percent: Math.max(0, Number(form.cpu_percent) || 0),
    server_limit: Math.max(0, Number(form.server_limit) || 0),
  };
}

export default function AdminPlansPage() {
  const queryClient = useQueryClient();
  const isRoot = useAuthStore((state) => state.user?.root_admin ?? false);
  const [createOpen, setCreateOpen] = useState(false);
  const [editing, setEditing] = useState<ResourcePlan | null>(null);
  const [applying, setApplying] = useState<ResourcePlan | null>(null);
  const [selectedUser, setSelectedUser] = useState("");
  const [form, setForm] = useState<PlanFormState>(emptyForm);

  const plans = useQuery({
    queryKey: ["admin-plans"],
    queryFn: async () => (await systemApi.plans()).data,
  });

  const users = useQuery({
    queryKey: ["admin-plan-users"],
    queryFn: async () => api.admin.users({ per_page: 100 }),
    enabled: applying !== null,
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["admin-plans"] });
    void queryClient.invalidateQueries({ queryKey: ["admin-users"] });
  };

  const createPlan = useMutation({
    mutationFn: (body: PlanInput) => systemApi.createPlan(body),
    onSuccess: () => {
      toast.success("Plan created");
      setCreateOpen(false);
      setForm(emptyForm);
      invalidate();
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Unable to create the plan"),
  });

  const updatePlan = useMutation({
    mutationFn: (plan: ResourcePlan) => systemApi.updatePlan(plan.id, toInput(form)),
    onSuccess: () => {
      toast.success("Plan updated");
      setEditing(null);
      invalidate();
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Unable to update the plan"),
  });

  const deletePlan = useMutation({
    mutationFn: (id: string) => systemApi.deletePlan(id),
    onSuccess: () => {
      toast.success("Plan deleted");
      invalidate();
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Unable to delete the plan"),
  });

  const applyPlan = useMutation({
    mutationFn: (plan: ResourcePlan) => systemApi.applyPlan(plan.id, selectedUser),
    onSuccess: (result) => {
      toast.success(`Applied ${result.data.plan} to ${result.data.username}`);
      setApplying(null);
      setSelectedUser("");
      invalidate();
    },
    onError: (error) =>
      toast.error(error instanceof ApiError ? error.message : "Unable to apply the plan"),
  });

  const list = plans.data ?? [];
  const submitting = createPlan.isPending || updatePlan.isPending;

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Resource plans"
        description="Reusable quota templates. Applying a plan rewrites the account's server slot and resource limits."
        actions={
          <Button
            size="sm"
            onClick={() => {
              setForm(emptyForm);
              setCreateOpen(true);
            }}
          >
            <Plus className="h-3.5 w-3.5" /> New plan
          </Button>
        }
      />

      {plans.error ? (
        <ErrorNotice
          message={plans.error instanceof Error ? plans.error.message : "Unable to load plans"}
        />
      ) : null}

      {plans.isLoading ? (
        <Card>
          <LoadingTable rows={3} columns={4} />
        </Card>
      ) : list.length === 0 ? (
        <EmptyState
          icon={<Boxes className="h-7 w-7" />}
          title="No plans yet"
          description="Group common limits into a plan so onboarding an account takes one click."
          action={
            <Button size="sm" onClick={() => setCreateOpen(true)}>
              Create the first plan
            </Button>
          }
        />
      ) : (
        <div className="grid gap-3 md:grid-cols-2 xl:grid-cols-3">
          {list.map((plan) => (
            <Card key={plan.id} className="p-4">
              <div className="flex items-start justify-between gap-2">
                <div className="min-w-0">
                  <div className="flex items-center gap-2">
                    <span className="truncate text-[13px] font-medium text-neutral-100">
                      {plan.name}
                    </span>
                    {plan.assigned > 0 ? (
                      <Badge variant="outline">{plan.assigned} assigned</Badge>
                    ) : null}
                  </div>
                  <p className="mt-1 min-h-[16px] text-[11px] leading-relaxed text-neutral-500">
                    {plan.description || "No description"}
                  </p>
                </div>
                <div className="flex shrink-0 items-center gap-0.5">
                  <Button
                    variant="ghost"
                    size="icon-sm"
                    aria-label={`Edit ${plan.name}`}
                    onClick={() => {
                      setForm(fromPlan(plan));
                      setEditing(plan);
                    }}
                  >
                    <Pencil className="h-3.5 w-3.5" />
                  </Button>
                  <ConfirmDialog
                    title="Delete plan"
                    description={`Delete ${plan.name}? Plans still assigned to accounts cannot be deleted.`}
                    confirmLabel="Delete plan"
                    pending={deletePlan.isPending}
                    onConfirm={() => deletePlan.mutate(plan.id)}
                    trigger={
                      <Button variant="ghost" size="icon-sm" aria-label={`Delete ${plan.name}`}>
                        <Trash2 className="h-3.5 w-3.5 text-red-400" />
                      </Button>
                    }
                  />
                </div>
              </div>

              <dl className="mt-3 grid grid-cols-2 gap-2">
                <Limit
                  label="Memory"
                  value={plan.memory_mb === 0 ? "Unlimited" : formatMegabytes(plan.memory_mb)}
                />
                <Limit
                  label="Disk"
                  value={plan.disk_mb === 0 ? "Unlimited" : formatMegabytes(plan.disk_mb)}
                />
                <Limit
                  label="CPU"
                  value={plan.cpu_percent === 0 ? "Unlimited" : `${plan.cpu_percent}%`}
                />
                <Limit label="Server slots" value={String(plan.server_limit)} />
              </dl>

              <Button
                variant="secondary"
                size="sm"
                className="mt-3 w-full"
                disabled={!isRoot}
                title={isRoot ? "Apply this plan to an account" : "Root administrator required"}
                onClick={() => {
                  setSelectedUser("");
                  setApplying(plan);
                }}
              >
                <UserCheck className="h-3.5 w-3.5" /> Apply to account
              </Button>
            </Card>
          ))}
        </div>
      )}

      <Dialog
        open={createOpen}
        onOpenChange={(open) => {
          setCreateOpen(open);
          if (!open) setForm(emptyForm);
        }}
      >
        <DialogContent className="max-h-[90vh] max-w-lg overflow-y-auto">
          <DialogHeader>
            <DialogTitle>New plan</DialogTitle>
            <DialogDescription>
              Zero means unlimited for memory, disk and CPU; zero server slots blocks new servers.
            </DialogDescription>
          </DialogHeader>
          <PlanFields form={form} setForm={setForm} />
          {createPlan.error ? (
            <ErrorNotice
              message={
                createPlan.error instanceof ApiError
                  ? createPlan.error.message
                  : "Create failed"
              }
            />
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setCreateOpen(false)}>
              Cancel
            </Button>
            <Button
              disabled={submitting || form.name.trim().length < 2}
              onClick={() => createPlan.mutate(toInput(form))}
            >
              {createPlan.isPending ? <Spinner /> : null}
              Create plan
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={editing !== null} onOpenChange={(open) => !open && setEditing(null)}>
        <DialogContent className="max-h-[90vh] max-w-lg overflow-y-auto">
          <DialogHeader>
            <DialogTitle>Edit {editing?.name}</DialogTitle>
            <DialogDescription>
              Changes apply to future assignments; accounts already on the plan keep their limits
              until the plan is applied again.
            </DialogDescription>
          </DialogHeader>
          <PlanFields form={form} setForm={setForm} />
          {updatePlan.error ? (
            <ErrorNotice
              message={
                updatePlan.error instanceof ApiError
                  ? updatePlan.error.message
                  : "Update failed"
              }
            />
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setEditing(null)}>
              Cancel
            </Button>
            <Button
              disabled={submitting}
              onClick={() => {
                if (editing) updatePlan.mutate(editing);
              }}
            >
              {updatePlan.isPending ? <Spinner /> : null}
              Save changes
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={applying !== null}
        onOpenChange={(open) => {
          if (!open) {
            setApplying(null);
            setSelectedUser("");
          }
        }}
      >
        <DialogContent className="max-w-md">
          <DialogHeader>
            <DialogTitle>Apply {applying?.name}</DialogTitle>
            <DialogDescription>
              The account's server slots, memory, disk and CPU limits are overwritten with this
              plan's values. Existing servers are not changed.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-1.5">
            <Label>Account</Label>
            <Select value={selectedUser} onValueChange={setSelectedUser}>
              <SelectTrigger>
                <SelectValue placeholder={users.isLoading ? "Loading accounts…" : "Choose an account"} />
              </SelectTrigger>
              <SelectContent>
                {(users.data?.data ?? []).map((user) => (
                  <SelectItem key={user.id} value={user.id}>
                    {user.username} · {user.email}
                  </SelectItem>
                ))}
              </SelectContent>
            </Select>
          </div>
          {applyPlan.error ? (
            <ErrorNotice
              message={
                applyPlan.error instanceof ApiError ? applyPlan.error.message : "Apply failed"
              }
            />
          ) : null}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setApplying(null)}>
              Cancel
            </Button>
            <Button
              disabled={applyPlan.isPending || !selectedUser}
              onClick={() => {
                if (applying) applyPlan.mutate(applying);
              }}
            >
              {applyPlan.isPending ? <Spinner /> : null}
              Apply plan
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function PlanFields({
  form,
  setForm,
}: {
  form: PlanFormState;
  setForm: (form: PlanFormState) => void;
}) {
  return (
    <div className="space-y-3.5">
      <div className="space-y-1.5">
        <Label htmlFor="plan-name">Name</Label>
        <Input
          id="plan-name"
          value={form.name}
          placeholder="Starter"
          onChange={(event) => setForm({ ...form, name: event.target.value })}
        />
      </div>
      <div className="space-y-1.5">
        <Label htmlFor="plan-description">Description</Label>
        <Input
          id="plan-description"
          value={form.description}
          placeholder="What this plan is for"
          onChange={(event) => setForm({ ...form, description: event.target.value })}
        />
      </div>
      <div className="grid gap-3 sm:grid-cols-2">
        <NumberField
          id="plan-memory"
          label="Memory (MB)"
          value={form.memory_mb}
          onChange={(value) => setForm({ ...form, memory_mb: value })}
        />
        <NumberField
          id="plan-disk"
          label="Disk (MB)"
          value={form.disk_mb}
          onChange={(value) => setForm({ ...form, disk_mb: value })}
        />
        <NumberField
          id="plan-cpu"
          label="CPU (%)"
          value={form.cpu_percent}
          onChange={(value) => setForm({ ...form, cpu_percent: value })}
        />
        <NumberField
          id="plan-servers"
          label="Server slots"
          value={form.server_limit}
          onChange={(value) => setForm({ ...form, server_limit: value })}
        />
      </div>
    </div>
  );
}

function NumberField({
  id,
  label,
  value,
  onChange,
}: {
  id: string;
  label: string;
  value: string;
  onChange: (value: string) => void;
}) {
  return (
    <div className="space-y-1.5">
      <Label htmlFor={id}>{label}</Label>
      <Input
        id={id}
        type="number"
        min={0}
        value={value}
        onChange={(event) => onChange(event.target.value)}
      />
    </div>
  );
}

function Limit({ label, value }: { label: string; value: string }) {
  return (
    <div className="rounded border border-neutral-900 px-2.5 py-1.5">
      <dt className="text-[9px] uppercase tracking-[0.08em] text-neutral-600">{label}</dt>
      <dd className="tabular text-[11.5px] text-neutral-300">{value}</dd>
    </div>
  );
}
