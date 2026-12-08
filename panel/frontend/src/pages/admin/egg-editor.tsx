import { useEffect, useMemo, useState, type FormEvent, type ReactNode } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  ArrowLeft,
  Download,
  Eye,
  Plus,
  Save,
  Trash2,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import type { EggVariable } from "@/lib/types";
import { cn, formatDateTime, formatRelative } from "@/lib/utils";
import { Button, buttonVariants } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Textarea } from "@/components/ui/textarea";
import { Badge } from "@/components/ui/badge";
import { Checkbox } from "@/components/ui/checkbox";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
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
  CopyButton,
  EmptyState,
  ErrorNotice,
  PageHeader,
  Spinner,
} from "@/components/common";

interface ImageRow {
  label: string;
  image: string;
}

interface FormState {
  name: string;
  description: string;
  author: string;
  categoryId: string;
  collectionId: string;
  startup: string;
  images: ImageRow[];
  variables: EggVariable[];
  configText: string;
  scriptsText: string;
}

interface ParsedObject {
  value?: Record<string, unknown>;
  error?: string;
}

function parseObject(text: string, label: string): ParsedObject {
  try {
    const parsed: unknown = JSON.parse(text);
    if (!parsed || typeof parsed !== "object" || Array.isArray(parsed)) {
      return { error: `${label} must be a JSON object` };
    }
    return { value: parsed as Record<string, unknown> };
  } catch (error) {
    return { error: error instanceof Error ? error.message : "Invalid JSON" };
  }
}

function errorText(error: unknown): string {
  if (error instanceof ApiError) return error.message;
  if (error instanceof Error) return error.message;
  return "Something went wrong. Please try again.";
}

function newVariable(): EggVariable {
  return {
    name: "",
    description: "",
    env_variable: "",
    default_value: "",
    user_viewable: true,
    user_editable: false,
    rules: "required|string",
  };
}

function Field({
  label,
  hint,
  children,
  className,
}: {
  label: string;
  hint?: string;
  children: ReactNode;
  className?: string;
}) {
  return (
    <div className={cn("space-y-1.5", className)}>
      <Label>{label}</Label>
      {children}
      {hint ? <p className="text-[10px] leading-relaxed text-neutral-700">{hint}</p> : null}
    </div>
  );
}

export default function EggEditorPage() {
  const { id = "" } = useParams();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [form, setForm] = useState<FormState | null>(null);
  const [validation, setValidation] = useState<string[]>([]);
  const [warnings, setWarnings] = useState<string[]>([]);
  const [rawOpen, setRawOpen] = useState(false);

  const egg = useQuery({
    queryKey: ["egg", id],
    queryFn: async () => (await api.admin.egg(id)).data,
    enabled: Boolean(id),
    retry: false,
  });

  const categories = useQuery({
    queryKey: ["egg-categories"],
    queryFn: async () => (await api.admin.categories()).data,
  });
  const collections = useQuery({
    queryKey: ["egg-collections"],
    queryFn: async () => (await api.admin.collections()).data,
  });

  useEffect(() => {
    if (!egg.data) return;
    const detail = egg.data;
    setForm({
      name: detail.name,
      description: detail.description,
      author: detail.author,
      categoryId: detail.category_id ?? "",
      collectionId: detail.collection_id ?? "",
      startup: detail.startup,
      images: Object.entries(detail.docker_images).map(([label, image]) => ({ label, image })),
      variables: detail.variables.map((variable) => ({ ...variable })),
      configText: JSON.stringify(detail.config ?? {}, null, 2),
      scriptsText: JSON.stringify(detail.scripts ?? {}, null, 2),
    });
  }, [egg.data]);

  const configCheck = useMemo(
    () => parseObject(form?.configText ?? "{}", "Config"),
    [form?.configText],
  );
  const scriptsCheck = useMemo(
    () => parseObject(form?.scriptsText ?? "{}", "Scripts"),
    [form?.scriptsText],
  );

  const patch = (changes: Partial<FormState>) => {
    setForm((current) => (current ? { ...current, ...changes } : current));
    setValidation([]);
  };

  const updateVariable = (index: number, changes: Partial<EggVariable>) => {
    if (!form) return;
    const variables = form.variables.map((variable, position) =>
      position === index ? { ...variable, ...changes } : variable,
    );
    patch({ variables });
  };

  const save = useMutation({
    mutationFn: async () => {
      if (!form) throw new Error("The egg is still loading");
      const config = parseObject(form.configText, "Config");
      const scripts = parseObject(form.scriptsText, "Scripts");
      if (config.error || scripts.error) throw new Error("Fix the JSON errors before saving");

      const images = form.images
        .map((row) => ({ label: row.label.trim(), image: row.image.trim() }))
        .filter((row) => row.label && row.image);

      return api.admin.updateEgg(id, {
        name: form.name.trim(),
        description: form.description,
        author: form.author,
        startup: form.startup,
        docker_images: Object.fromEntries(images.map((row) => [row.label, row.image])),
        variables: form.variables.map((variable) => {
          const next: Record<string, unknown> = {
            ...variable,
            env_variable: variable.env_variable.trim(),
            name: variable.name.trim() || variable.env_variable.trim(),
          };
          if (typeof next.field_type === "string" && !next.field_type.trim()) {
            delete next.field_type;
          }
          return next;
        }),
        config: config.value,
        scripts: scripts.value,
        ...(form.categoryId ? { category_id: form.categoryId } : {}),
        ...(form.collectionId ? { collection_id: form.collectionId } : {}),
      });
    },
    onSuccess: (response) => {
      setWarnings(response.data.warnings);
      if (response.data.warnings.length > 0) {
        toast.warning(`Egg saved with ${response.data.warnings.length} warning(s)`);
      } else {
        toast.success("Egg updated");
      }
      void queryClient.invalidateQueries({ queryKey: ["egg", id] });
      void queryClient.invalidateQueries({ queryKey: ["eggs"] });
      void queryClient.invalidateQueries({ queryKey: ["egg-categories"] });
      void queryClient.invalidateQueries({ queryKey: ["egg-collections"] });
    },
    onError: (error) => toast.error(errorText(error)),
  });

  const remove = useMutation({
    mutationFn: () => api.admin.deleteEgg(id),
    onSuccess: () => {
      toast.success("Egg deleted");
      void queryClient.invalidateQueries({ queryKey: ["eggs"] });
      void queryClient.invalidateQueries({ queryKey: ["egg-categories"] });
      void queryClient.invalidateQueries({ queryKey: ["egg-collections"] });
      navigate("/admin/eggs", { replace: true });
    },
    onError: (error) => toast.error(errorText(error)),
  });

  const submit = (event: FormEvent) => {
    event.preventDefault();
    if (!form) return;

    const issues: string[] = [];
    if (!form.name.trim()) issues.push("Name is required.");
    if (!form.startup.trim()) issues.push("Startup command is required.");
    if (configCheck.error) issues.push(`Config: ${configCheck.error}`);
    if (scriptsCheck.error) issues.push(`Scripts: ${scriptsCheck.error}`);

    const images = form.images.filter((row) => row.label.trim() && row.image.trim());
    if (images.length === 0) issues.push("Add at least one docker image.");

    const seen = new Set<string>();
    form.variables.forEach((variable, index) => {
      const env = variable.env_variable.trim();
      if (!env) {
        issues.push(`Variable ${index + 1}: environment variable name is required.`);
      } else if (!/^[A-Za-z0-9_]+$/.test(env)) {
        issues.push(`Variable ${index + 1}: “${env}” may only contain letters, numbers and underscores.`);
      } else if (seen.has(env)) {
        issues.push(`Variable ${index + 1}: “${env}” is defined more than once.`);
      }
      seen.add(env);
    });

    if (issues.length > 0) {
      setValidation(issues);
      return;
    }
    setValidation([]);
    save.mutate();
  };

  if (egg.isLoading) {
    return (
      <div className="space-y-4">
        <Skeleton className="h-4 w-28" />
        <Skeleton className="h-10 w-72" />
        <Skeleton className="h-48 w-full" />
        <Skeleton className="h-48 w-full" />
      </div>
    );
  }

  if (egg.isError || !egg.data) {
    const notFound = egg.error instanceof ApiError && egg.error.status === 404;
    return (
      <div className="space-y-4">
        <Link
          to="/admin/eggs"
          className="inline-flex items-center gap-1.5 text-[11px] text-neutral-500 hover:text-neutral-200"
        >
          <ArrowLeft className="h-3 w-3" /> Egg library
        </Link>
        <EmptyState
          title={notFound ? "Egg not found" : "Unable to load this egg"}
          description={notFound ? "It may have been deleted. Return to the library and pick another egg." : errorText(egg.error)}
          action={
            <Link to="/admin/eggs" className={buttonVariants({ size: "sm" })}>
              Back to library
            </Link>
          }
        />
      </div>
    );
  }

  if (!form) return null;
  const detail = egg.data;

  return (
    <div>
      <Link
        to="/admin/eggs"
        className="inline-flex items-center gap-1.5 text-[11px] text-neutral-500 transition-colors hover:text-neutral-200"
      >
        <ArrowLeft className="h-3 w-3" /> Egg library
      </Link>

      <form id="egg-form" onSubmit={submit} className="mt-3 space-y-5">
        <PageHeader
          eyebrow="Egg editor"
          title={form.name || "Untitled egg"}
          description={`Imported from ${detail.source || "unknown source"}${
            detail.source_url ? ` · ${detail.source_url}` : ""
          }`}
          actions={
            <>
              <Badge variant="outline" className="mr-1 hidden sm:inline-flex">
                {detail.server_count} {detail.server_count === 1 ? "server" : "servers"}
              </Badge>
              <Dialog open={rawOpen} onOpenChange={setRawOpen}>
                <DialogTrigger asChild>
                  <Button variant="secondary" size="sm">
                    <Eye className="h-3.5 w-3.5" /> Raw egg
                  </Button>
                </DialogTrigger>
                <DialogContent className="max-w-3xl">
                  <DialogHeader>
                    <DialogTitle>Stored egg document</DialogTitle>
                    <DialogDescription>
                      The original Pterodactyl document preserved at import, including fields Blooming
                      does not model.
                    </DialogDescription>
                  </DialogHeader>
                  <pre className="max-h-[520px] overflow-auto rounded border border-neutral-800 bg-neutral-950/70 p-3 font-mono text-[11px] leading-relaxed text-neutral-400">
                    {JSON.stringify(detail.raw, null, 2)}
                  </pre>
                  <DialogFooter>
                    <Badge variant="outline">{detail.uuid}</Badge>
                  </DialogFooter>
                </DialogContent>
              </Dialog>
              <a
                href={api.admin.exportUrl(id)}
                download
                className={cn(buttonVariants({ variant: "secondary", size: "sm" }))}
              >
                <Download className="h-3.5 w-3.5" /> Export
              </a>
              <ConfirmDialog
                title="Delete egg"
                description={`Delete “${detail.name}”? Servers using this egg must be removed first.`}
                confirmLabel="Delete egg"
                pending={remove.isPending}
                onConfirm={() => remove.mutate()}
                trigger={
                  <Button variant="destructive-outline" size="sm">
                    <Trash2 className="h-3.5 w-3.5" /> Delete
                  </Button>
                }
              />
              <Button type="submit" size="sm" disabled={save.isPending}>
                {save.isPending ? <Spinner className="border-primary-foreground/30 border-t-primary-foreground" /> : <Save className="h-3.5 w-3.5" />}
                Save changes
              </Button>
            </>
          }
        />

        {validation.length > 0 ? (
          <div className="rounded-md border border-red-900/60 bg-red-950/20 px-3 py-2.5">
            <div className="flex items-center gap-2 text-[12px] font-medium text-red-300">
              <AlertTriangle className="h-3.5 w-3.5" /> Fix these before saving
            </div>
            <ul className="mt-1.5 space-y-0.5 pl-5">
              {validation.map((issue, index) => (
                <li key={index} className="list-disc text-[11px] leading-relaxed text-red-300/90">
                  {issue}
                </li>
              ))}
            </ul>
          </div>
        ) : null}

        {warnings.length > 0 ? (
          <div className="rounded-md border border-amber-900/60 bg-amber-950/20 px-3 py-2.5">
            <div className="flex items-center gap-2 text-[12px] font-medium text-amber-300">
              <AlertTriangle className="h-3.5 w-3.5" /> Saved with warnings
            </div>
            <ul className="mt-1.5 space-y-0.5 pl-5">
              {warnings.map((warning, index) => (
                <li key={index} className="list-disc text-[11px] leading-relaxed text-amber-300/90">
                  {warning}
                </li>
              ))}
            </ul>
          </div>
        ) : null}

        {save.error ? <ErrorNotice message={errorText(save.error)} /> : null}

        <Card>
          <CardHeader>
            <CardTitle>Identity</CardTitle>
            <CardDescription>How this egg appears in the library and server creator.</CardDescription>
          </CardHeader>
          <CardContent className="space-y-3.5">
            <div className="grid gap-3 sm:grid-cols-2">
              <Field label="Name">
                <Input
                  value={form.name}
                  onChange={(event) => patch({ name: event.target.value })}
                  maxLength={191}
                />
              </Field>
              <Field label="Author">
                <Input
                  value={form.author}
                  onChange={(event) => patch({ author: event.target.value })}
                  placeholder="support@pterodactyl.io"
                />
              </Field>
            </div>
            <Field label="Description">
              <Textarea
                value={form.description}
                onChange={(event) => patch({ description: event.target.value })}
                className="min-h-[70px]"
              />
            </Field>
            <div className="grid gap-3 sm:grid-cols-2">
              <Field label="Category" hint="Choose “Keep current” to leave the existing category in place.">
                <Select
                  value={form.categoryId || "keep"}
                  onValueChange={(value) => patch({ categoryId: value === "keep" ? "" : value })}
                >
                  <SelectTrigger>
                    <SelectValue placeholder="Keep current" />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="keep">Keep current</SelectItem>
                    {categories.data?.map((category) => (
                      <SelectItem key={category.id} value={category.id}>
                        {category.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </Field>
              <Field label="Collection" hint="Collections group the batch this egg was imported with.">
                <Select
                  value={form.collectionId || "keep"}
                  onValueChange={(value) => patch({ collectionId: value === "keep" ? "" : value })}
                >
                  <SelectTrigger>
                    <SelectValue placeholder="Keep current" />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="keep">Keep current</SelectItem>
                    {collections.data?.map((collection) => (
                      <SelectItem key={collection.id} value={collection.id}>
                        {collection.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </Field>
            </div>
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>Startup & images</CardTitle>
            <CardDescription>
              Placeholders such as <code className="text-neutral-400">{"{{SERVER_PORT}}"}</code> and{" "}
              <code className="text-neutral-400">{"{{server.build.default.port}}"}</code> are rendered
              when the server starts.
            </CardDescription>
          </CardHeader>
          <CardContent className="space-y-4">
            <Field label="Startup command">
              <Input
                value={form.startup}
                onChange={(event) => patch({ startup: event.target.value })}
                className="font-mono text-xs"
              />
            </Field>

            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <Label>Docker images</Label>
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={() => patch({ images: [...form.images, { label: "", image: "" }] })}
                >
                  <Plus className="h-3.5 w-3.5" /> Add image
                </Button>
              </div>
              {form.images.length === 0 ? (
                <p className="rounded border border-dashed border-neutral-800 px-3 py-4 text-center text-[11px] text-neutral-600">
                  No docker images configured. Add at least one.
                </p>
              ) : (
                form.images.map((row, index) => (
                  <div key={index} className="flex items-center gap-2">
                    <Input
                      value={row.label}
                      onChange={(event) => {
                        const images = form.images.map((image, position) =>
                          position === index ? { ...image, label: event.target.value } : image,
                        );
                        patch({ images });
                      }}
                      placeholder="Java 21"
                      className="sm:max-w-[180px]"
                    />
                    <Input
                      value={row.image}
                      onChange={(event) => {
                        const images = form.images.map((image, position) =>
                          position === index ? { ...image, image: event.target.value } : image,
                        );
                        patch({ images });
                      }}
                      placeholder="ghcr.io/parkervcp/yolks:java_21"
                      className="font-mono text-xs"
                    />
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Remove image"
                      onClick={() => patch({ images: form.images.filter((_, position) => position !== index) })}
                    >
                      <X className="h-3.5 w-3.5" />
                    </Button>
                  </div>
                ))
              )}
            </div>
          </CardContent>
        </Card>

        <Card>
          <CardHeader className="flex-row items-start justify-between">
            <div>
              <CardTitle>Variables</CardTitle>
              <CardDescription>
                Environment variables exposed to the install script and runtime.
              </CardDescription>
            </div>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => patch({ variables: [...form.variables, newVariable()] })}
            >
              <Plus className="h-3.5 w-3.5" /> Add variable
            </Button>
          </CardHeader>
          <CardContent className="space-y-3">
            {form.variables.length === 0 ? (
              <p className="rounded border border-dashed border-neutral-800 px-3 py-6 text-center text-[11px] text-neutral-600">
                This egg has no variables. Most eggs define at least one.
              </p>
            ) : (
              form.variables.map((variable, index) => (
                <div key={index} className="space-y-3 rounded-md border border-neutral-900 p-3">
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex min-w-0 items-center gap-2">
                      <Badge variant="outline">{index + 1}</Badge>
                      <code className="truncate font-mono text-[11px] text-neutral-500">
                        {variable.env_variable || "NEW_VARIABLE"}
                      </code>
                      {variable.field_type ? <Badge variant="muted">{variable.field_type}</Badge> : null}
                    </div>
                    <Button
                      variant="ghost"
                      size="icon-sm"
                      aria-label="Remove variable"
                      onClick={() =>
                        patch({ variables: form.variables.filter((_, position) => position !== index) })
                      }
                    >
                      <X className="h-3.5 w-3.5" />
                    </Button>
                  </div>

                  <div className="grid gap-2.5 sm:grid-cols-2">
                    <Field label="Environment variable">
                      <Input
                        value={variable.env_variable}
                        onChange={(event) => updateVariable(index, { env_variable: event.target.value })}
                        placeholder="SERVER_JARFILE"
                        className="font-mono text-xs"
                      />
                    </Field>
                    <Field label="Display name">
                      <Input
                        value={variable.name}
                        onChange={(event) => updateVariable(index, { name: event.target.value })}
                        placeholder="Server jar file"
                      />
                    </Field>
                    <Field label="Default value">
                      <Input
                        value={variable.default_value}
                        onChange={(event) => updateVariable(index, { default_value: event.target.value })}
                      />
                    </Field>
                    <Field label="Validation rules">
                      <Input
                        value={variable.rules}
                        onChange={(event) => updateVariable(index, { rules: event.target.value })}
                        placeholder="required|string|max:20"
                        className="font-mono text-xs"
                      />
                    </Field>
                    <Field label="Field type" hint="Optional UI hint, e.g. text or password.">
                      <Input
                        value={typeof variable.field_type === "string" ? variable.field_type : ""}
                        onChange={(event) => updateVariable(index, { field_type: event.target.value })}
                        placeholder="text"
                      />
                    </Field>
                    <div className="flex items-end gap-4 pb-1">
                      <label className="flex items-center gap-2 text-[11px] text-neutral-400">
                        <Checkbox
                          checked={variable.user_viewable}
                          onCheckedChange={(checked) =>
                            updateVariable(index, { user_viewable: checked === true })
                          }
                        />
                        Viewable
                      </label>
                      <label className="flex items-center gap-2 text-[11px] text-neutral-400">
                        <Checkbox
                          checked={variable.user_editable}
                          onCheckedChange={(checked) =>
                            updateVariable(index, { user_editable: checked === true })
                          }
                        />
                        Editable
                      </label>
                    </div>
                  </div>
                  <Field label="Description">
                    <Input
                      value={variable.description}
                      onChange={(event) => updateVariable(index, { description: event.target.value })}
                    />
                  </Field>
                </div>
              ))
            )}
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>Config & scripts</CardTitle>
            <CardDescription>
              JSON objects. Blooming stores them as typed objects and re-encodes Pterodactyl's
              string-valued <code className="text-neutral-400">config.files</code>,{" "}
              <code className="text-neutral-400">startup</code> and{" "}
              <code className="text-neutral-400">logs</code> on export.
            </CardDescription>
          </CardHeader>
          <CardContent className="grid gap-4 lg:grid-cols-2">
            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <Label>Config</Label>
                <Badge variant={configCheck.error ? "danger" : "success"}>
                  {configCheck.error ? "Invalid JSON" : "Valid JSON"}
                </Badge>
              </div>
              <Textarea
                value={form.configText}
                onChange={(event) => patch({ configText: event.target.value })}
                className="min-h-[300px] font-mono text-[11px] leading-relaxed"
                spellCheck={false}
              />
              {configCheck.error ? (
                <p className="text-[10.5px] text-red-400">{configCheck.error}</p>
              ) : null}
            </div>
            <div className="space-y-1.5">
              <div className="flex items-center justify-between">
                <Label>Scripts</Label>
                <Badge variant={scriptsCheck.error ? "danger" : "success"}>
                  {scriptsCheck.error ? "Invalid JSON" : "Valid JSON"}
                </Badge>
              </div>
              <Textarea
                value={form.scriptsText}
                onChange={(event) => patch({ scriptsText: event.target.value })}
                className="min-h-[300px] font-mono text-[11px] leading-relaxed"
                spellCheck={false}
              />
              {scriptsCheck.error ? (
                <p className="text-[10.5px] text-red-400">{scriptsCheck.error}</p>
              ) : null}
            </div>
          </CardContent>
        </Card>

        <Card>
          <CardHeader>
            <CardTitle>Metadata</CardTitle>
            <CardDescription>Read-only import information.</CardDescription>
          </CardHeader>
          <CardContent className="grid gap-3 text-[11.5px] sm:grid-cols-2">
            <div className="space-y-1">
              <div className="text-[9.5px] uppercase tracking-[0.1em] text-neutral-700">Egg ID</div>
              <div className="flex items-center gap-1.5">
                <code className="break-all font-mono text-[11px] text-neutral-400">{detail.id}</code>
                <CopyButton value={detail.id} label="" className="h-6 px-1.5" />
              </div>
            </div>
            <div className="space-y-1">
              <div className="text-[9.5px] uppercase tracking-[0.1em] text-neutral-700">UUID</div>
              <div className="flex items-center gap-1.5">
                <code className="break-all font-mono text-[11px] text-neutral-400">{detail.uuid}</code>
                <CopyButton value={detail.uuid} label="" className="h-6 px-1.5" />
              </div>
            </div>
            <div>
              <div className="text-[9.5px] uppercase tracking-[0.1em] text-neutral-700">Source</div>
              <div className="mt-0.5 text-neutral-300">
                {detail.source || "unknown"}{" "}
                {detail.source_url ? (
                  <a
                    href={detail.source_url}
                    target="_blank"
                    rel="noreferrer"
                    className="break-all text-neutral-500 underline-offset-4 hover:text-neutral-200 hover:underline"
                  >
                    {detail.source_url}
                  </a>
                ) : null}
              </div>
            </div>
            <div>
              <div className="text-[9.5px] uppercase tracking-[0.1em] text-neutral-700">Updated</div>
              <div className="mt-0.5 text-neutral-300">
                {formatDateTime(detail.updated_at)} ({formatRelative(detail.updated_at)})
              </div>
            </div>
            <div>
              <div className="text-[9.5px] uppercase tracking-[0.1em] text-neutral-700">Created</div>
              <div className="mt-0.5 text-neutral-300">{formatDateTime(detail.created_at)}</div>
            </div>
            <div>
              <div className="text-[9.5px] uppercase tracking-[0.1em] text-neutral-700">Servers using this egg</div>
              <div className="mt-0.5 text-neutral-300">{detail.server_count}</div>
            </div>
          </CardContent>
        </Card>
      </form>
    </div>
  );
}
