import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Bookmark,
  Pencil,
  Play,
  Plus,
  Scissors,
  Terminal,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { automationApi, type CommandSnippet, type StartupPreset } from "@/lib/features/automation";
import { formatRelative } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Badge } from "@/components/ui/badge";
import { ConfirmDialog, CopyButton, EmptyState, ErrorNotice, Spinner } from "@/components/common";
import { useServer } from "./layout";

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "The request could not be completed.";
}

export default function AutomationPage() {
  const { server, can } = useServer();
  const uuid = server.uuid;
  const queryClient = useQueryClient();
  const canWriteSnippets = can("snippet.update");
  const canWritePresets = can("preset.update");
  const canManageBackups = can("backup.policy");

  const snippets = useQuery({
    queryKey: ["snippets", uuid],
    queryFn: async () => (await automationApi.snippets(uuid)).data,
  });
  const presets = useQuery({
    queryKey: ["startup-presets", uuid],
    queryFn: async () => (await automationApi.presets(uuid)).data,
  });
  const startup = useQuery({
    queryKey: ["startup", uuid],
    queryFn: async () => (await api.client.startup(uuid)).data,
  });
  const policy = useQuery({
    queryKey: ["backup-policy", uuid],
    queryFn: async () => (await automationApi.policy(uuid)).data,
    enabled: canManageBackups,
  });

  const [editor, setEditor] = useState<{ id?: string; name: string; command: string } | null>(null);
  const [presetOpen, setPresetOpen] = useState(false);
  const [presetName, setPresetName] = useState("");
  const [keepCount, setKeepCount] = useState("5");
  const [keepDays, setKeepDays] = useState("0");

  useEffect(() => {
    if (!policy.data) return;
    setKeepCount(String(policy.data.backup_keep_count));
    setKeepDays(String(policy.data.backup_keep_days));
  }, [policy.data]);

  const invalidateSnippets = () =>
    void queryClient.invalidateQueries({ queryKey: ["snippets", uuid] });

  const saveSnippet = useMutation({
    mutationFn: (input: { id?: string; name: string; command: string }) =>
      input.id
        ? automationApi.updateSnippet(uuid, input.id, { name: input.name, command: input.command })
        : automationApi.createSnippet(uuid, { name: input.name, command: input.command }),
    onSuccess: () => {
      toast.success("Snippet saved");
      setEditor(null);
      invalidateSnippets();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const removeSnippet = useMutation({
    mutationFn: (snippet: CommandSnippet) => automationApi.deleteSnippet(uuid, snippet.id),
    onSuccess: () => {
      toast.success("Snippet deleted");
      invalidateSnippets();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const createPreset = useMutation({
    mutationFn: async () => {
      if (!startup.data) throw new ApiError("Startup data is still loading");
      const environment: Record<string, string> = {};
      for (const variable of startup.data.variables) {
        if (variable.user_editable) {
          environment[variable.env_variable] = variable.value;
        }
      }
      return automationApi.createPreset(uuid, {
        name: presetName.trim(),
        environment,
        image: startup.data.image,
      });
    },
    onSuccess: () => {
      toast.success("Preset saved from the current startup");
      setPresetOpen(false);
      setPresetName("");
      void queryClient.invalidateQueries({ queryKey: ["startup-presets", uuid] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const applyPreset = useMutation({
    mutationFn: (preset: StartupPreset) => automationApi.applyPreset(uuid, preset.id),
    onSuccess: (result) => {
      toast.success("Preset applied");
      if (result.meta.node_sync !== "ok") {
        toast.warning("Saved, but the node has not acknowledged the change yet");
      }
      void queryClient.invalidateQueries({ queryKey: ["startup-presets", uuid] });
      void queryClient.invalidateQueries({ queryKey: ["startup", uuid] });
      void queryClient.invalidateQueries({ queryKey: ["server", uuid] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const removePreset = useMutation({
    mutationFn: (preset: StartupPreset) => automationApi.deletePreset(uuid, preset.id),
    onSuccess: () => {
      toast.success("Preset deleted");
      void queryClient.invalidateQueries({ queryKey: ["startup-presets", uuid] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const savePolicy = useMutation({
    mutationFn: () =>
      automationApi.updatePolicy(uuid, {
        backup_keep_count: Number(keepCount) || 0,
        backup_keep_days: Number(keepDays) || 0,
      }),
    onSuccess: () => {
      toast.success("Retention policy saved");
      void queryClient.invalidateQueries({ queryKey: ["backup-policy", uuid] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const prune = useMutation({
    mutationFn: () => automationApi.prune(uuid),
    onSuccess: (result) => {
      toast.success(
        `Pruned ${result.data.removed} backup${result.data.removed === 1 ? "" : "s"}; ${result.data.kept} kept`,
      );
      void queryClient.invalidateQueries({ queryKey: ["backups", uuid] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const snippetList = snippets.data ?? [];
  const presetList = presets.data ?? [];
  const variableCount = startup.data?.variables.filter((variable) => variable.user_editable).length ?? 0;

  return (
    <div className="space-y-4">
      <div className="rounded border border-neutral-900 bg-neutral-950/40 px-3 py-2 text-[10.5px] leading-relaxed text-neutral-600">
        Automation keeps routine operations close to the console: reusable commands, snapshot presets
        for startup variables, and retention rules that stop backups from filling the node.
      </div>

      <Card>
        <CardHeader className="flex-row items-start justify-between gap-2">
          <div>
            <CardTitle>Command snippets</CardTitle>
            <CardDescription>Saved commands you can copy straight into the console.</CardDescription>
          </div>
          {canWriteSnippets ? (
            <Button size="sm" onClick={() => setEditor({ name: "", command: "" })}>
              <Plus className="h-3.5 w-3.5" /> New snippet
            </Button>
          ) : null}
        </CardHeader>
        <CardContent className="space-y-2">
          {snippets.isLoading ? (
            <div className="flex items-center gap-2 py-3 text-xs text-neutral-500">
              <Spinner /> Loading snippets…
            </div>
          ) : snippets.isError ? (
            <ErrorNotice message={errorMessage(snippets.error)} />
          ) : snippetList.length === 0 ? (
            <EmptyState
              icon={<Bookmark className="h-6 w-6" />}
              title="No snippets yet"
              description="Save the commands you run most often so every subuser can reuse them verbatim."
            />
          ) : (
            <div className="divide-y divide-neutral-900 overflow-hidden rounded border border-neutral-900">
              {snippetList.map((snippet) => (
                <div
                  key={snippet.id}
                  className="flex flex-col gap-2 px-3 py-2.5 sm:flex-row sm:items-center sm:justify-between"
                >
                  <div className="min-w-0">
                    <div className="flex items-center gap-2">
                      <Terminal className="h-3 w-3 shrink-0 text-neutral-600" />
                      <span className="truncate text-[12.5px] font-medium text-neutral-200">
                        {snippet.name}
                      </span>
                      <span className="text-[10px] text-neutral-700">
                        {snippet.created_by_name ?? "system"} · {formatRelative(snippet.updated_at)}
                      </span>
                    </div>
                    <code className="mt-1 block truncate font-mono text-[11px] text-neutral-500">
                      {snippet.command}
                    </code>
                  </div>
                  <div className="flex shrink-0 items-center gap-1">
                    <CopyButton value={snippet.command} label="Copy" className="h-7 px-2 text-[11px]" />
                    {canWriteSnippets ? (
                      <>
                        <Button
                          variant="ghost"
                          size="icon-sm"
                          aria-label={`Edit ${snippet.name}`}
                          onClick={() =>
                            setEditor({ id: snippet.id, name: snippet.name, command: snippet.command })
                          }
                        >
                          <Pencil className="h-3.5 w-3.5" />
                        </Button>
                        <ConfirmDialog
                          title="Delete snippet"
                          description={`Delete “${snippet.name}”? This cannot be undone.`}
                          confirmLabel="Delete"
                          pending={removeSnippet.isPending}
                          onConfirm={() => removeSnippet.mutate(snippet)}
                          trigger={
                            <Button variant="ghost" size="icon-sm" aria-label={`Delete ${snippet.name}`}>
                              <Trash2 className="h-3.5 w-3.5" />
                            </Button>
                          }
                        />
                      </>
                    ) : null}
                  </div>
                </div>
              ))}
            </div>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader className="flex-row items-start justify-between gap-2">
          <div>
            <CardTitle>Startup presets</CardTitle>
            <CardDescription>
              Snapshot the current variables and image, then switch back to them in one click.
            </CardDescription>
          </div>
          {canWritePresets ? (
            <Button
              size="sm"
              variant="secondary"
              disabled={!startup.data}
              onClick={() => setPresetOpen(true)}
            >
              <Plus className="h-3.5 w-3.5" /> Save current
            </Button>
          ) : null}
        </CardHeader>
        <CardContent className="space-y-2">
          {presets.isLoading ? (
            <div className="flex items-center gap-2 py-3 text-xs text-neutral-500">
              <Spinner /> Loading presets…
            </div>
          ) : presets.isError ? (
            <ErrorNotice message={errorMessage(presets.error)} />
          ) : presetList.length === 0 ? (
            <EmptyState
              icon={<Play className="h-6 w-6" />}
              title="No presets saved"
              description={`${variableCount} editable variable${variableCount === 1 ? "" : "s"} would be captured from the current startup configuration.`}
            />
          ) : (
            <div className="divide-y divide-neutral-900 overflow-hidden rounded border border-neutral-900">
              {presetList.map((preset) => {
                const count = Object.keys(preset.environment ?? {}).length;
                return (
                  <div
                    key={preset.id}
                    className="flex flex-col gap-2 px-3 py-2.5 sm:flex-row sm:items-center sm:justify-between"
                  >
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="truncate text-[12.5px] font-medium text-neutral-200">
                          {preset.name}
                        </span>
                        <Badge variant="outline">{count} variables</Badge>
                        {preset.image ? (
                          <span className="truncate font-mono text-[10px] text-neutral-600">
                            {preset.image}
                          </span>
                        ) : null}
                      </div>
                      <div className="mt-1 text-[10px] text-neutral-700">
                        saved {formatRelative(preset.created_at)}
                      </div>
                    </div>
                    {canWritePresets ? (
                      <div className="flex shrink-0 items-center gap-1">
                        <ConfirmDialog
                          title="Apply preset"
                          description={`Apply “${preset.name}”? The server startup variables and image are replaced. Restart the server to use them.`}
                          confirmLabel="Apply"
                          destructive={false}
                          pending={applyPreset.isPending}
                          onConfirm={() => applyPreset.mutate(preset)}
                          trigger={
                            <Button variant="secondary" size="sm">
                              <Play className="h-3.5 w-3.5" /> Apply
                            </Button>
                          }
                        />
                        <ConfirmDialog
                          title="Delete preset"
                          description={`Delete “${preset.name}”?`}
                          confirmLabel="Delete"
                          pending={removePreset.isPending}
                          onConfirm={() => removePreset.mutate(preset)}
                          trigger={
                            <Button variant="ghost" size="icon-sm" aria-label={`Delete ${preset.name}`}>
                              <Trash2 className="h-3.5 w-3.5" />
                            </Button>
                          }
                        />
                      </div>
                    ) : null}
                  </div>
                );
              })}
            </div>
          )}
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Backup retention</CardTitle>
          <CardDescription>
            Automatic rules for completed backups. Pruning runs when you ask; zero disables a rule.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-3">
          {!canManageBackups ? (
            <Badge variant="outline">Your account cannot change backup policy</Badge>
          ) : policy.isLoading ? (
            <div className="flex items-center gap-2 text-xs text-neutral-500">
              <Spinner /> Loading policy…
            </div>
          ) : policy.isError ? (
            <ErrorNotice message={errorMessage(policy.error)} />
          ) : (
            <>
              <div className="grid gap-3 sm:grid-cols-2">
                <div className="space-y-1.5">
                  <Label htmlFor="keep-count">Keep the newest backups</Label>
                  <Input
                    id="keep-count"
                    type="number"
                    min={0}
                    max={200}
                    value={keepCount}
                    onChange={(event) => setKeepCount(event.target.value)}
                  />
                </div>
                <div className="space-y-1.5">
                  <Label htmlFor="keep-days">Delete completed backups older than (days)</Label>
                  <Input
                    id="keep-days"
                    type="number"
                    min={0}
                    max={3650}
                    value={keepDays}
                    onChange={(event) => setKeepDays(event.target.value)}
                  />
                </div>
              </div>
              <div className="flex flex-wrap items-center gap-2">
                <Button size="sm" disabled={savePolicy.isPending} onClick={() => savePolicy.mutate()}>
                  {savePolicy.isPending ? <Spinner /> : null} Save policy
                </Button>
                <ConfirmDialog
                  title="Prune backups"
                  description="Delete completed backups that fall outside the saved policy? Archives are removed from the node."
                  confirmLabel="Prune now"
                  pending={prune.isPending}
                  onConfirm={() => prune.mutate()}
                  trigger={
                    <Button variant="secondary" size="sm">
                      <Scissors className="h-3.5 w-3.5" /> Prune now
                    </Button>
                  }
                />
                <span className="text-[10px] text-neutral-600">
                  Only completed backups are considered. Running jobs are never deleted.
                </span>
              </div>
            </>
          )}
        </CardContent>
      </Card>

      <Dialog open={editor !== null} onOpenChange={(open) => !open && setEditor(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{editor?.id ? "Edit snippet" : "New snippet"}</DialogTitle>
            <DialogDescription>
              Snippets are visible to everyone with console access on this server.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-3">
            <div className="space-y-1.5">
              <Label htmlFor="snippet-name">Name</Label>
              <Input
                id="snippet-name"
                value={editor?.name ?? ""}
                onChange={(event) =>
                  setEditor((current) => (current ? { ...current, name: event.target.value } : current))
                }
                placeholder="Save world"
                maxLength={60}
              />
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="snippet-command">Command</Label>
              <Textarea
                id="snippet-command"
                value={editor?.command ?? ""}
                onChange={(event) =>
                  setEditor((current) =>
                    current ? { ...current, command: event.target.value } : current,
                  )
                }
                placeholder="save-all"
                className="font-mono text-xs"
                rows={3}
                maxLength={4000}
              />
            </div>
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setEditor(null)}>
              Cancel
            </Button>
            <Button
              disabled={saveSnippet.isPending || !editor?.name.trim() || !editor?.command.trim()}
              onClick={() => editor && saveSnippet.mutate(editor)}
            >
              Save snippet
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={presetOpen} onOpenChange={setPresetOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Save startup preset</DialogTitle>
            <DialogDescription>
              Captures the {variableCount} editable variable{variableCount === 1 ? "" : "s"} and the
              current docker image.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-1.5">
            <Label htmlFor="preset-name">Name</Label>
            <Input
              id="preset-name"
              value={presetName}
              onChange={(event) => setPresetName(event.target.value)}
              placeholder="Vanilla 1.21"
              maxLength={60}
            />
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setPresetOpen(false)}>
              Cancel
            </Button>
            <Button
              disabled={createPreset.isPending || !presetName.trim()}
              onClick={() => createPreset.mutate()}
            >
              Save preset
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
