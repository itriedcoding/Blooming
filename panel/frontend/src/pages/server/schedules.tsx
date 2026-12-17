import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { CalendarClock, History, Pencil, Plus, Trash2, X } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { automationApi } from "@/lib/features/automation";
import { cronLabel, formatDateTime, formatRelative } from "@/lib/utils";
import type { Schedule } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { Badge } from "@/components/ui/badge";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  ConfirmDialog,
  EmptyState,
  ErrorNotice,
  LoadingTable,
  Spinner,
} from "@/components/common";
import { useServer } from "./layout";

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "The schedule request failed.";
}

const actions = [
  { value: "start", label: "Start server" },
  { value: "restart", label: "Restart server" },
  { value: "stop", label: "Stop server" },
  { value: "kill", label: "Kill server" },
  { value: "command", label: "Send command" },
  { value: "backup", label: "Create backup" },
];

interface TaskDraft {
  action: string;
  payload: string;
  time_offset: number;
}

interface ScheduleForm {
  name: string;
  minute: string;
  hour: string;
  day: string;
  month: string;
  weekday: string;
  active: boolean;
  only_online: boolean;
  tasks: TaskDraft[];
}

function emptyForm(): ScheduleForm {
  return {
    name: "",
    minute: "0",
    hour: "3",
    day: "*",
    month: "*",
    weekday: "*",
    active: true,
    only_online: false,
    tasks: [],
  };
}

function formFrom(schedule: Schedule): ScheduleForm {
  return {
    name: schedule.name,
    minute: schedule.cron.minute,
    hour: schedule.cron.hour,
    day: schedule.cron.day_of_month,
    month: schedule.cron.month,
    weekday: schedule.cron.day_of_week,
    active: schedule.active,
    only_online: schedule.only_online,
    tasks: schedule.tasks.map((task) => ({
      action: task.action,
      payload: task.payload,
      time_offset: task.time_offset,
    })),
  };
}

function actionLabel(action: string): string {
  return actions.find((entry) => entry.value === action)?.label ?? action;
}

export default function SchedulesPage() {
  const { server, can } = useServer();
  const uuid = server.uuid;
  const queryClient = useQueryClient();

  const [open, setOpen] = useState(false);
  const [editing, setEditing] = useState<Schedule | null>(null);
  const [form, setForm] = useState<ScheduleForm>(emptyForm());
  const [historyFor, setHistoryFor] = useState<Schedule | null>(null);

  const schedules = useQuery({
    queryKey: ["schedules", uuid],
    queryFn: async () => (await api.schedules.list(uuid)).data,
    enabled: Boolean(uuid),
  });

  const runs = useQuery({
    queryKey: ["schedule-runs", uuid, historyFor?.id],
    queryFn: async () => (await automationApi.scheduleRuns(uuid, historyFor!.id)).data,
    enabled: historyFor !== null,
  });

  const invalidate = () => {
    void queryClient.invalidateQueries({ queryKey: ["schedules", uuid] });
  };

  const submit = useMutation({
    mutationFn: () => {
      const body = {
        name: form.name.trim(),
        minute: form.minute.trim(),
        hour: form.hour.trim(),
        day: form.day.trim(),
        month: form.month.trim(),
        weekday: form.weekday.trim(),
        active: form.active,
        only_online: form.only_online,
        tasks: form.tasks.map((task) => ({
          action: task.action,
          payload: task.payload.trim(),
          time_offset: task.time_offset,
        })),
      };
      return editing
        ? api.schedules.update(uuid, editing.id, body)
        : api.schedules.create(uuid, body);
    },
    onSuccess: () => {
      toast.success(editing ? "Schedule updated" : "Schedule created");
      setOpen(false);
      setEditing(null);
      setForm(emptyForm());
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const toggle = useMutation({
    mutationFn: (schedule: Schedule) =>
      api.schedules.update(uuid, schedule.id, { active: !schedule.active }),
    onSuccess: () => {
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const remove = useMutation({
    mutationFn: (schedule: Schedule) => api.schedules.remove(uuid, schedule.id),
    onSuccess: () => {
      toast.success("Schedule deleted");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const list = schedules.data ?? [];
  const cronInvalid = [form.minute, form.hour, form.day, form.month, form.weekday].some(
    (field) => !field.trim(),
  );
  const tasksInvalid = form.tasks.some(
    (task) =>
      task.time_offset < 0 ||
      task.time_offset > 86400 ||
      (task.action === "command" && !task.payload.trim()),
  );
  const invalid = !form.name.trim() || cronInvalid || tasksInvalid;

  const updateTask = (index: number, patch: Partial<TaskDraft>) => {
    setForm((current) => ({
      ...current,
      tasks: current.tasks.map((task, taskIndex) =>
        taskIndex === index ? { ...task, ...patch } : task,
      ),
    }));
  };

  const setCron = (key: "minute" | "hour" | "day" | "month" | "weekday", value: string) => {
    setForm((current) => {
      switch (key) {
        case "minute":
          return { ...current, minute: value };
        case "hour":
          return { ...current, hour: value };
        case "day":
          return { ...current, day: value };
        case "month":
          return { ...current, month: value };
        case "weekday":
          return { ...current, weekday: value };
      }
    });
  };

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-end justify-between gap-2">
        <div>
          <h2 className="text-sm font-medium text-neutral-100">Schedules</h2>
          <p className="mt-0.5 text-xs text-neutral-500">
            Cron-triggered power actions, commands and backups for this server.
          </p>
        </div>
        {can("schedule.create") ? (
          <Button
            size="sm"
            disabled={list.length >= 10}
            onClick={() => {
              setEditing(null);
              setForm(emptyForm());
              setOpen(true);
            }}
          >
            <Plus className="h-3.5 w-3.5" /> New schedule
          </Button>
        ) : null}
      </div>

      {schedules.isLoading ? (
        <Card>
          <LoadingTable rows={3} columns={3} />
        </Card>
      ) : schedules.isError ? (
        <ErrorNotice message={errorMessage(schedules.error)} />
      ) : list.length === 0 ? (
        <EmptyState
          icon={<CalendarClock className="h-7 w-7" />}
          title="No schedules"
          description="Automate restarts, backups and console commands with standard five-field cron expressions."
          action={
            can("schedule.create") ? (
              <Button
                size="sm"
                onClick={() => {
                  setEditing(null);
                  setForm(emptyForm());
                  setOpen(true);
                }}
              >
                Create a schedule
              </Button>
            ) : undefined
          }
        />
      ) : (
        <div className="space-y-3">
          {list.map((schedule) => (
            <Card key={schedule.id}>
              <CardContent className="space-y-3 p-4">
                <div className="flex flex-col gap-3 sm:flex-row sm:items-start sm:justify-between">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="truncate text-[13px] font-medium text-neutral-100">{schedule.name}</span>
                      <Badge variant={schedule.active ? "success" : "muted"}>
                        {schedule.active ? "Active" : "Paused"}
                      </Badge>
                      {schedule.only_online ? <Badge variant="outline">Only when online</Badge> : null}
                    </div>
                    <div className="mt-1.5 flex flex-wrap items-center gap-x-3 gap-y-1 text-[10.5px] text-neutral-600">
                      <code className="rounded bg-neutral-900 px-1.5 py-0.5 text-neutral-400">
                        {cronLabel(schedule.cron)}
                      </code>
                      <span>next {schedule.active ? formatRelative(schedule.next_run_at) : "paused"}</span>
                      <span>last {formatRelative(schedule.last_run_at)}</span>
                    </div>
                  </div>
                  <div className="flex shrink-0 items-center gap-1.5">
                    <Switch
                      checked={schedule.active}
                      disabled={!can("schedule.update") || toggle.isPending}
                      onCheckedChange={() => toggle.mutate(schedule)}
                      aria-label={schedule.active ? "Pause schedule" : "Activate schedule"}
                    />
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() => setHistoryFor(schedule)}
                    >
                      <History className="h-3.5 w-3.5" /> History
                    </Button>
                    {can("schedule.update") ? (
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={() => {
                          setEditing(schedule);
                          setForm(formFrom(schedule));
                          setOpen(true);
                        }}
                      >
                        <Pencil className="h-3.5 w-3.5" /> Edit
                      </Button>
                    ) : null}
                    {can("schedule.delete") ? (
                      <ConfirmDialog
                        title="Delete schedule"
                        description={`Delete “${schedule.name}”? Its tasks stop running immediately.`}
                        confirmLabel="Delete"
                        pending={remove.isPending}
                        onConfirm={() => remove.mutate(schedule)}
                        trigger={
                          <Button variant="ghost" size="icon-sm" aria-label={`Delete ${schedule.name}`}>
                            <Trash2 className="h-3.5 w-3.5" />
                          </Button>
                        }
                      />
                    ) : null}
                  </div>
                </div>

                {schedule.tasks.length > 0 ? (
                  <div className="flex flex-wrap gap-1.5">
                    {schedule.tasks.map((task) => (
                      <span
                        key={task.id}
                        className="inline-flex items-center gap-1.5 rounded border border-neutral-800 bg-neutral-950/60 px-2 py-1 text-[10px] text-neutral-400"
                      >
                        <span className="text-neutral-600">+{task.time_offset}s</span>
                        {actionLabel(task.action)}
                        {task.action === "command" && task.payload ? (
                          <code className="max-w-[220px] truncate text-neutral-500">{task.payload}</code>
                        ) : null}
                      </span>
                    ))}
                  </div>
                ) : (
                  <p className="text-[10px] text-neutral-700">No tasks attached.</p>
                )}
              </CardContent>
            </Card>
          ))}
        </div>
      )}

      <p className="text-[10px] text-neutral-700">
        Cron uses server time and five fields: minute, hour, day of month, month, day of week. A server
        holds at most 10 schedules with 20 tasks each.
      </p>

      <Dialog
        open={open}
        onOpenChange={(next) => {
          setOpen(next);
          if (!next) {
            setEditing(null);
            setForm(emptyForm());
          }
        }}
      >
        <DialogContent className="max-h-[90vh] max-w-2xl overflow-y-auto">
          <DialogHeader>
            <DialogTitle>{editing ? "Edit schedule" : "New schedule"}</DialogTitle>
            <DialogDescription>
              Tasks run in order at their offset from the cron trigger.
            </DialogDescription>
          </DialogHeader>

          <div className="space-y-4">
            <div className="space-y-1.5">
              <Label htmlFor="schedule-name">Name</Label>
              <Input
                id="schedule-name"
                value={form.name}
                onChange={(event) => setForm({ ...form, name: event.target.value })}
                placeholder="Nightly restart"
              />
            </div>

            <div>
              <div className="mb-1.5 text-[11px] font-medium uppercase tracking-[0.08em] text-neutral-500">
                Cron expression
              </div>
              <div className="grid grid-cols-5 gap-2">
                {(
                  [
                    ["minute", "Minute"],
                    ["hour", "Hour"],
                    ["day", "Day"],
                    ["month", "Month"],
                    ["weekday", "Weekday"],
                  ] as const
                ).map(([key, label]) => (
                  <div key={key} className="space-y-1">
                    <Label htmlFor={`cron-${key}`} className="text-[9px]">
                      {label}
                    </Label>
                    <Input
                      id={`cron-${key}`}
                      value={form[key]}
                      onChange={(event) => setCron(key, event.target.value)}
                      className="h-8 px-2 text-center font-mono text-xs"
                    />
                  </div>
                ))}
              </div>
              <p className="mt-1 text-[10px] text-neutral-600">
                Example: 0 3 * * * runs every day at 03:00. Allowed characters: digits, * , - /
              </p>
            </div>

            <div className="flex flex-wrap gap-6">
              <label className="flex items-center gap-2 text-xs text-neutral-300">
                <Switch
                  checked={form.active}
                  onCheckedChange={(active) => setForm({ ...form, active })}
                />
                Active
              </label>
              <label className="flex items-center gap-2 text-xs text-neutral-300">
                <Switch
                  checked={form.only_online}
                  onCheckedChange={(only_online) => setForm({ ...form, only_online })}
                />
                Only run when the server is online
              </label>
            </div>

            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <div className="text-[11px] font-medium uppercase tracking-[0.08em] text-neutral-500">
                  Tasks
                </div>
                <Button
                  variant="secondary"
                  size="sm"
                  disabled={form.tasks.length >= 20}
                  onClick={() =>
                    setForm({
                      ...form,
                      tasks: [...form.tasks, { action: "restart", payload: "", time_offset: 0 }],
                    })
                  }
                >
                  <Plus className="h-3.5 w-3.5" /> Add task
                </Button>
              </div>

              {form.tasks.length === 0 ? (
                <p className="rounded border border-dashed border-neutral-800 px-3 py-4 text-center text-[11px] text-neutral-600">
                  No tasks yet. Add at least one action.
                </p>
              ) : (
                <div className="space-y-2">
                  {form.tasks.map((task, index) => (
                    <div
                      key={index}
                      className="grid gap-2 rounded border border-neutral-900 bg-neutral-950/40 p-2.5 sm:grid-cols-[1fr_1.4fr_90px_28px]"
                    >
                      <Select
                        value={task.action}
                        onValueChange={(action) => updateTask(index, { action })}
                      >
                        <SelectTrigger className="h-8 text-xs">
                          <SelectValue />
                        </SelectTrigger>
                        <SelectContent>
                          {actions.map((action) => (
                            <SelectItem key={action.value} value={action.value}>
                              {action.label}
                            </SelectItem>
                          ))}
                        </SelectContent>
                      </Select>

                      <Input
                        value={task.payload}
                        onChange={(event) => updateTask(index, { payload: event.target.value })}
                        placeholder={task.action === "command" ? "say Restarting soon" : "No payload"}
                        disabled={task.action !== "command"}
                        className="h-8 font-mono text-xs"
                      />

                      <div className="relative">
                        <Input
                          type="number"
                          min={0}
                          max={86400}
                          value={task.time_offset}
                          onChange={(event) =>
                            updateTask(index, { time_offset: Number(event.target.value) })
                          }
                          className="h-8 pr-6 text-xs"
                        />
                        <span className="pointer-events-none absolute right-2 top-1/2 -translate-y-1/2 text-[9px] text-neutral-600">
                          s
                        </span>
                      </div>

                      <Button
                        variant="ghost"
                        size="icon-sm"
                        aria-label="Remove task"
                        onClick={() =>
                          setForm({
                            ...form,
                            tasks: form.tasks.filter((_, taskIndex) => taskIndex !== index),
                          })
                        }
                      >
                        <X className="h-3.5 w-3.5" />
                      </Button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>

          <DialogFooter>
            <Button variant="secondary" onClick={() => setOpen(false)}>
              Cancel
            </Button>
            <Button disabled={invalid || submit.isPending} onClick={() => submit.mutate()}>
              {submit.isPending ? <Spinner /> : null}
              {editing ? "Save schedule" : "Create schedule"}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={historyFor !== null} onOpenChange={(next) => !next && setHistoryFor(null)}>
        <DialogContent className="max-w-2xl">
          <DialogHeader>
            <DialogTitle>Run history</DialogTitle>
            <DialogDescription>
              The last 20 executions of “{historyFor?.name}”. Each schedule keeps the 50 most recent
              runs.
            </DialogDescription>
          </DialogHeader>
          {runs.isLoading ? (
            <Card>
              <CardContent className="flex items-center gap-2 py-6 text-xs text-neutral-500">
                <Spinner /> Loading runs…
              </CardContent>
            </Card>
          ) : runs.isError ? (
            <ErrorNotice message={errorMessage(runs.error)} />
          ) : (runs.data ?? []).length === 0 ? (
            <p className="rounded border border-dashed border-neutral-800 px-3 py-6 text-center text-[11px] text-neutral-600">
              This schedule has not run yet.
            </p>
          ) : (
            <div className="max-h-[360px] space-y-2 overflow-y-auto">
              {(runs.data ?? []).map((run) => {
                const seconds = run.finished_at
                  ? Math.max(
                      0,
                      Math.round(
                        (new Date(run.finished_at).getTime() - new Date(run.started_at).getTime()) /
                          1000,
                      ),
                    )
                  : null;
                return (
                  <div
                    key={run.id}
                    className="flex flex-col gap-1.5 rounded border border-neutral-900 px-3 py-2 sm:flex-row sm:items-center sm:justify-between"
                  >
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <Badge variant={run.status === "success" ? "success" : "danger"}>
                          {run.status}
                        </Badge>
                        <span
                          className="text-[10.5px] text-neutral-500"
                          title={formatDateTime(run.started_at)}
                        >
                          {formatRelative(run.started_at)}
                        </span>
                        <span className="text-[10.5px] text-neutral-600">
                          {run.tasks_run} task{run.tasks_run === 1 ? "" : "s"} ·{" "}
                          {seconds === null ? "running…" : `${seconds}s`}
                        </span>
                      </div>
                      {run.error ? (
                        <div className="mt-1 break-words text-[10.5px] text-red-400">
                          {run.error}
                        </div>
                      ) : null}
                    </div>
                  </div>
                );
              })}
            </div>
          )}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setHistoryFor(null)}>
              Close
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
