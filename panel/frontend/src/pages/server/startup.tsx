import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Download, Info, Save, Upload } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { snapshotApi, type StartupSnapshot } from "@/lib/features/snapshot";
import type { ServerVariable } from "@/lib/types";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Badge } from "@/components/ui/badge";
import { ErrorNotice, LoadingTable, Spinner } from "@/components/common";
import { useServer } from "./layout";

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "Unable to update startup.";
}

function isRequired(variable: ServerVariable): boolean {
  return variable.rules.split("|").some((rule) => rule.trim() === "required");
}

function isPassword(variable: ServerVariable): boolean {
  return variable.rules.includes("password") || variable.field_type === "password";
}

function isNumeric(variable: ServerVariable): boolean {
  return (
    variable.field_type === "number" ||
    /\b(integer|numeric)\b/.test(variable.rules)
  );
}

export default function StartupPage() {
  const { server, can } = useServer();
  const uuid = server.uuid;
  const queryClient = useQueryClient();
  const editable = can("startup.update");

  const startup = useQuery({
    queryKey: ["startup", uuid],
    queryFn: async () => (await api.client.startup(uuid)).data,
    enabled: Boolean(uuid),
  });

  const [environment, setEnvironment] = useState<Record<string, string>>({});
  const [image, setImage] = useState("");
  const [pendingImport, setPendingImport] = useState<StartupSnapshot | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const canExport = can("startup.read");

  useEffect(() => {
    if (!startup.data) return;
    const values: Record<string, string> = {};
    for (const variable of startup.data.variables) {
      values[variable.env_variable] = variable.value;
    }
    setEnvironment(values);
    setImage(startup.data.image);
  }, [startup.data]);

  const save = useMutation({
    mutationFn: () => {
      if (!startup.data) throw new Error("Startup data is not loaded");
      const payload: Record<string, string> = {};
      for (const variable of startup.data.variables) {
        if (variable.user_editable) {
          payload[variable.env_variable] = environment[variable.env_variable] ?? "";
        }
      }
      return api.client.updateStartup(uuid, { environment: payload, image });
    },
    onSuccess: (result) => {
      toast.success("Startup configuration saved");
      if (result.meta.node_sync !== "ok") {
        toast.warning("Saved, but the node did not acknowledge the change yet");
      }
      void queryClient.invalidateQueries({ queryKey: ["startup", uuid] });
      void queryClient.invalidateQueries({ queryKey: ["server", uuid] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const exportConfig = useMutation({
    mutationFn: async () => {
      const { data } = await snapshotApi.export(uuid);
      const blob = new Blob([JSON.stringify(data, null, 2)], { type: "application/json" });
      const url = URL.createObjectURL(blob);
      const link = document.createElement("a");
      link.href = url;
      link.download = `server-${server.uuid_short}-startup.json`;
      document.body.appendChild(link);
      link.click();
      link.remove();
      URL.revokeObjectURL(url);
      return data;
    },
    onSuccess: () => toast.success("Configuration exported"),
    onError: (error) => toast.error(errorMessage(error)),
  });

  const importConfig = useMutation({
    mutationFn: (snapshot: StartupSnapshot) => snapshotApi.import(uuid, snapshot),
    onSuccess: (result) => {
      const count = result.data.changed.length;
      toast.success(count > 0 ? `Configuration imported (${count} variable${count === 1 ? "" : "s"} changed)` : "Configuration imported");
      if (result.meta.node_sync !== "ok") {
        toast.warning("Imported, but the node did not acknowledge the change yet");
      }
      setPendingImport(null);
      void queryClient.invalidateQueries({ queryKey: ["startup", uuid] });
      void queryClient.invalidateQueries({ queryKey: ["server", uuid] });
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const onPickFile = async (file: File | undefined) => {
    if (!file) return;
    try {
      const parsed = JSON.parse(await file.text()) as Partial<StartupSnapshot>;
      if (!parsed || typeof parsed !== "object" || typeof parsed.environment !== "object" || parsed.environment === null) {
        throw new Error("invalid snapshot file: missing environment object");
      }
      setPendingImport({
        version: 1,
        exported_at: typeof parsed.exported_at === "string" ? parsed.exported_at : "",
        server: parsed.server ?? { name: "", uuid_short: "" },
        egg: parsed.egg ?? { name: "" },
        startup: typeof parsed.startup === "string" ? parsed.startup : "",
        image: typeof parsed.image === "string" ? parsed.image : "",
        environment: parsed.environment,
      });
    } catch (error) {
      toast.error(error instanceof Error ? `Could not read snapshot: ${error.message}` : "Could not read snapshot file");
    }
  };

  if (startup.isLoading) {
    return (
      <Card>
        <LoadingTable rows={5} columns={2} />
      </Card>
    );
  }

  if (startup.isError || !startup.data) {
    return <ErrorNotice message={startup.error instanceof ApiError ? startup.error.message : "Startup data could not be loaded."} />;
  }

  const data = startup.data;
  const images = Object.entries(data.docker_images ?? {});
  const variables = data.variables;
  const requiredMissing = variables.filter(
    (variable) =>
      variable.user_editable &&
      isRequired(variable) &&
      !(environment[variable.env_variable] ?? "").trim(),
  );
  const readOnly = variables.filter((variable) => !variable.user_editable);

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div>
          <h2 className="text-sm font-medium text-neutral-100">Startup configuration</h2>
          <p className="mt-0.5 text-xs text-neutral-500">
            Runtime image and egg variables used to render the launch command.
          </p>
        </div>
        <div className="flex flex-wrap items-center gap-1.5">
          {canExport ? (
            <Button
              variant="secondary"
              size="sm"
              disabled={exportConfig.isPending}
              onClick={() => exportConfig.mutate()}
            >
              {exportConfig.isPending ? <Spinner /> : <Download className="h-3.5 w-3.5" />}
              Export config
            </Button>
          ) : null}
          {editable ? (
            <>
              <input
                ref={fileInput}
                type="file"
                accept=".json,application/json"
                className="hidden"
                onChange={(event) => {
                  const file = event.target.files?.[0];
                  event.target.value = "";
                  void onPickFile(file);
                }}
              />
              <Button
                variant="secondary"
                size="sm"
                disabled={importConfig.isPending}
                onClick={() => fileInput.current?.click()}
              >
                <Upload className="h-3.5 w-3.5" />
                Import config
              </Button>
              <Button
                size="sm"
                disabled={save.isPending || requiredMissing.length > 0}
                onClick={() => save.mutate()}
              >
                {save.isPending ? <Spinner /> : <Save className="h-3.5 w-3.5" />}
                Save changes
              </Button>
            </>
          ) : (
            <Badge variant="outline">Read only</Badge>
          )}
        </div>
      </div>

      <Card>
        <CardHeader>
          <CardTitle>Runtime</CardTitle>
          <CardDescription>The docker image and rendered launch command.</CardDescription>
        </CardHeader>
        <CardContent className="space-y-4">
          <div className="space-y-1.5">
            <Label>Docker image</Label>
            {images.length > 0 ? (
              <Select value={image} onValueChange={setImage} disabled={!editable}>
                <SelectTrigger>
                  <SelectValue placeholder="Select an image" />
                </SelectTrigger>
                <SelectContent>
                  {images.map(([label, value]) => (
                    <SelectItem key={`${label}-${value}`} value={value}>
                      <span className="flex items-center gap-2">
                        <span>{label}</span>
                        <span className="font-mono text-[10px] text-neutral-600">{value}</span>
                      </span>
                    </SelectItem>
                  ))}
                  {images.every(([, value]) => value !== image) && image ? (
                    <SelectItem value={image}>{image}</SelectItem>
                  ) : null}
                </SelectContent>
              </Select>
            ) : (
              <div className="rounded border border-neutral-800 bg-neutral-950 px-3 py-2 font-mono text-xs text-neutral-400">
                {image || "No image configured"}
              </div>
            )}
          </div>

          <div className="space-y-1.5">
            <Label>Rendered startup command</Label>
            <pre className="overflow-x-auto rounded border border-neutral-800 bg-neutral-950/60 p-3 font-mono text-[11px] leading-relaxed text-neutral-300">
              {data.startup}
            </pre>
            <p className="flex items-center gap-1.5 text-[10px] text-neutral-600">
              <Info className="h-3 w-3" />
              The command updates after saving. Restart the server to apply the new image or variables.
            </p>
          </div>
        </CardContent>
      </Card>

      <Card>
        <CardHeader>
          <CardTitle>Variables</CardTitle>
          <CardDescription>
            {variables.length} variable{variables.length === 1 ? "" : "s"} exposed by {data.egg.name}.
            Required fields are marked.
          </CardDescription>
        </CardHeader>
        <CardContent className="space-y-4">
          {variables.length === 0 ? (
            <p className="py-4 text-center text-xs text-neutral-600">This egg has no viewable variables.</p>
          ) : (
            <div className="grid gap-4 md:grid-cols-2">
              {variables.map((variable) => {
                const value = environment[variable.env_variable] ?? "";
                const fieldId = `var-${variable.env_variable}`;
                return (
                  <div key={variable.env_variable} className="space-y-1.5">
                    <div className="flex items-center justify-between gap-2">
                      <Label htmlFor={fieldId} className="normal-case tracking-normal text-neutral-300">
                        {variable.name || variable.env_variable}
                        {isRequired(variable) ? <span className="ml-1 text-red-400">*</span> : null}
                      </Label>
                      <code className="text-[9px] text-neutral-700">{variable.env_variable}</code>
                    </div>
                    {variable.user_editable ? (
                      <Input
                        id={fieldId}
                        type={isPassword(variable) ? "password" : isNumeric(variable) ? "number" : "text"}
                        value={value}
                        onChange={(event) =>
                          setEnvironment((current) => ({
                            ...current,
                            [variable.env_variable]: event.target.value,
                          }))
                        }
                        disabled={!editable}
                        className="font-mono text-xs"
                        autoComplete="off"
                      />
                    ) : (
                      <div className="rounded border border-neutral-900 bg-neutral-950/60 px-3 py-2 font-mono text-[11px] text-neutral-500">
                        {value || "(empty)"}
                      </div>
                    )}
                    {variable.description ? (
                      <p className="text-[10px] leading-relaxed text-neutral-600">{variable.description}</p>
                    ) : null}
                  </div>
                );
              })}
            </div>
          )}

          {requiredMissing.length > 0 ? (
            <p className="text-[11px] text-amber-400">
              Required variables are empty: {requiredMissing.map((variable) => variable.env_variable).join(", ")}
            </p>
          ) : null}

          {readOnly.length > 0 ? (
            <p className="text-[10px] text-neutral-600">
              {readOnly.length} variable{readOnly.length === 1 ? " is" : "s are"} managed by the
              administrator and shown read-only.
            </p>
          ) : null}
        </CardContent>
      </Card>

      <div className="rounded border border-neutral-900 bg-neutral-950/40 px-3 py-2 text-[10.5px] leading-relaxed text-neutral-600">
        Values are validated against the egg rules. If a required variable is empty the panel refuses
        the save instead of writing an unrenderable startup command.
      </div>

      <Dialog open={pendingImport !== null} onOpenChange={(open) => !open && !importConfig.isPending && setPendingImport(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Import configuration</DialogTitle>
            <DialogDescription>
              Apply this snapshot to {server.name}? It overwrites the current runtime image and the
              user-editable variables listed in the file. Other variables stay unchanged.
            </DialogDescription>
          </DialogHeader>
          {pendingImport ? (
            <div className="space-y-2 rounded border border-neutral-900 bg-neutral-950/50 p-3 text-[11px] text-neutral-400">
              <div className="flex flex-wrap items-center gap-2">
                {pendingImport.server.name ? (
                  <Badge variant="outline">{pendingImport.server.name}</Badge>
                ) : null}
                {pendingImport.egg.name ? <Badge variant="outline">{pendingImport.egg.name}</Badge> : null}
                <span className="text-[10.5px] text-neutral-600">
                  {Object.keys(pendingImport.environment).length} variable
                  {Object.keys(pendingImport.environment).length === 1 ? "" : "s"}
                </span>
              </div>
              {pendingImport.image ? (
                <div className="truncate font-mono text-[10.5px] text-neutral-500">{pendingImport.image}</div>
              ) : null}
            </div>
          ) : null}
          <DialogFooter>
            <Button
              variant="secondary"
              size="sm"
              disabled={importConfig.isPending}
              onClick={() => setPendingImport(null)}
            >
              Cancel
            </Button>
            <Button
              size="sm"
              disabled={importConfig.isPending || !pendingImport}
              onClick={() => pendingImport && importConfig.mutate(pendingImport)}
            >
              {importConfig.isPending ? <Spinner /> : <Upload className="h-3.5 w-3.5" />}
              Import configuration
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
