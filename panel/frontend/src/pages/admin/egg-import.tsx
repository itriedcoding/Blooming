import { useMemo, useState } from "react";
import { Link } from "react-router-dom";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  AlertTriangle,
  ArrowRight,
  CheckCircle2,
  ClipboardPaste,
  FileJson,
  FileUp,
  Link2,
  Upload,
  X,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import type { ImportResult } from "@/lib/types";
import { cn, formatBytes } from "@/lib/utils";
import { Button, buttonVariants } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Textarea } from "@/components/ui/textarea";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Badge } from "@/components/ui/badge";
import { Checkbox } from "@/components/ui/checkbox";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { EmptyState, ErrorNotice, PageHeader, Stat, Spinner } from "@/components/common";

type ImportMode = "paste" | "files" | "url";

interface ImportOptions {
  categoryId: string;
  collectionId: string;
  collectionName: string;
  force: boolean;
}

function errorText(error: unknown): string {
  if (error instanceof ApiError) return error.message;
  if (error instanceof Error) return error.message;
  return "Something went wrong. Please try again.";
}

function parseDocuments(text: string): Record<string, unknown>[] {
  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (error) {
    throw new Error(`Invalid JSON: ${error instanceof Error ? error.message : "parse failed"}`);
  }
  if (Array.isArray(parsed)) {
    return parsed as Record<string, unknown>[];
  }
  if (parsed && typeof parsed === "object") {
    const object = parsed as Record<string, unknown>;
    if (Array.isArray(object.eggs)) {
      return object.eggs as Record<string, unknown>[];
    }
    if (object.data && Array.isArray((object.data as Record<string, unknown>).eggs)) {
      return (object.data as Record<string, unknown>).eggs as Record<string, unknown>[];
    }
    return [object];
  }
  throw new Error("Expected an egg object, an array of eggs, or a collection with an eggs array");
}

function importBody(documents: unknown[], options: ImportOptions): Record<string, unknown> {
  const body: Record<string, unknown> = { force: options.force };
  if (documents.length === 1) {
    body.egg = documents[0];
  } else {
    body.eggs = documents;
  }
  if (options.categoryId !== "none") body.category_id = options.categoryId;
  if (options.collectionId !== "none") {
    body.collection_id = options.collectionId;
  } else if (options.collectionName.trim()) {
    body.collection_name = options.collectionName.trim();
  }
  return body;
}

function urlBody(url: string, options: ImportOptions): Record<string, unknown> {
  const body: Record<string, unknown> = { url, force: options.force };
  if (options.categoryId !== "none") body.category_id = options.categoryId;
  if (options.collectionId !== "none") {
    body.collection_id = options.collectionId;
  } else if (options.collectionName.trim()) {
    body.collection_name = options.collectionName.trim();
  }
  return body;
}

function emptyResult(): ImportResult {
  return { imported: [], duplicates: [], failed: [], warnings: [] };
}

function mergeResults(results: ImportResult[]): ImportResult {
  return results.reduce<ImportResult>(
    (merged, result) => ({
      imported: [...merged.imported, ...result.imported],
      duplicates: [...merged.duplicates, ...result.duplicates],
      failed: [...merged.failed, ...result.failed],
      warnings: [...merged.warnings, ...result.warnings],
    }),
    emptyResult(),
  );
}

export default function EggImportPage() {
  const queryClient = useQueryClient();
  const [mode, setMode] = useState<ImportMode>("paste");
  const [paste, setPaste] = useState("");
  const [files, setFiles] = useState<File[]>([]);
  const [urls, setUrls] = useState("");
  const [categoryId, setCategoryId] = useState("none");
  const [collectionId, setCollectionId] = useState("none");
  const [collectionName, setCollectionName] = useState("");
  const [force, setForce] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const [progress, setProgress] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [result, setResult] = useState<ImportResult | null>(null);

  const categories = useQuery({
    queryKey: ["egg-categories"],
    queryFn: async () => (await api.admin.categories()).data,
  });
  const collections = useQuery({
    queryKey: ["egg-collections"],
    queryFn: async () => (await api.admin.collections()).data,
  });

  const options: ImportOptions = { categoryId, collectionId, collectionName, force };

  const pasteCheck = useMemo(() => {
    if (!paste.trim()) return null;
    try {
      const documents = parseDocuments(paste);
      return { count: documents.length, error: null as string | null };
    } catch (parseError) {
      return { count: 0, error: errorText(parseError) };
    }
  }, [paste]);

  const urlCount = urls
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean).length;

  const runImport = async () => {
    setError(null);
    setResult(null);
    setSubmitting(true);
    const collected: ImportResult[] = [];

    try {
      if (mode === "paste") {
        if (!paste.trim()) throw new Error("Paste an egg document first");
        const documents = parseDocuments(paste);
        if (documents.length === 0) throw new Error("No egg documents found in that JSON");
        setProgress(`Importing ${documents.length} ${documents.length === 1 ? "egg" : "eggs"}…`);
        const response = await api.admin.importEgg(importBody(documents, options));
        collected.push(response.data);
      } else if (mode === "files") {
        if (files.length === 0) throw new Error("Choose at least one .json file");
        for (let index = 0; index < files.length; index += 1) {
          const file = files[index];
          setProgress(`Importing ${index + 1} of ${files.length}: ${file.name}`);
          try {
            const documents = parseDocuments(await file.text());
            if (documents.length === 0) throw new Error("No egg documents found in this file");
            const response = await api.admin.importEgg(importBody(documents, options));
            collected.push(response.data);
          } catch (fileError) {
            collected.push({
              ...emptyResult(),
              failed: [{ name: file.name, errors: [errorText(fileError)] }],
            });
          }
        }
      } else {
        const list = urls
          .split(/\r?\n/)
          .map((line) => line.trim())
          .filter(Boolean);
        if (list.length === 0) throw new Error("Enter at least one https URL");
        for (let index = 0; index < list.length; index += 1) {
          const url = list[index];
          setProgress(`Fetching ${index + 1} of ${list.length}…`);
          try {
            const response = await api.admin.importEggUrl(urlBody(url, options));
            collected.push(response.data);
          } catch (urlError) {
            collected.push({
              ...emptyResult(),
              failed: [{ name: url, errors: [errorText(urlError)] }],
            });
          }
        }
      }

      const merged = mergeResults(collected);
      setResult(merged);

      if (merged.imported.length > 0) {
        toast.success(
          `Imported ${merged.imported.length} ${merged.imported.length === 1 ? "egg" : "eggs"}`,
        );
        void queryClient.invalidateQueries({ queryKey: ["eggs"] });
        void queryClient.invalidateQueries({ queryKey: ["egg-categories"] });
        void queryClient.invalidateQueries({ queryKey: ["egg-collections"] });
      } else if (merged.failed.length > 0) {
        toast.error("No eggs were imported");
      } else if (merged.duplicates.length > 0) {
        toast.message("All eggs already exist", {
          description: "Enable “Replace duplicates” to import them anyway.",
        });
      }
    } catch (importError) {
      setError(errorText(importError));
    } finally {
      setSubmitting(false);
      setProgress("");
    }
  };

  const counts = result
    ? {
        imported: result.imported.length,
        duplicates: result.duplicates.length,
        failed: result.failed.length,
        warnings: result.warnings.length,
      }
    : null;

  return (
    <div>
      <PageHeader
        eyebrow="Egg library"
        title="Import eggs"
        description="Drop in Pterodactyl eggs as JSON. Blooming normalizes string-encoded config, validates variables and stores the original document for round-trip export."
        actions={
          <Link to="/admin/eggs" className={cn(buttonVariants({ variant: "secondary", size: "sm" }))}>
            Back to library
          </Link>
        }
      />

      <div className="grid gap-4 lg:grid-cols-[1fr_320px]">
        <Card>
          <CardContent className="p-4">
            <Tabs value={mode} onValueChange={(value) => setMode(value as ImportMode)}>
              <TabsList className="w-full justify-start">
                <TabsTrigger value="paste">
                  <ClipboardPaste className="h-3.5 w-3.5" /> Paste JSON
                </TabsTrigger>
                <TabsTrigger value="files">
                  <FileUp className="h-3.5 w-3.5" /> Upload files
                </TabsTrigger>
                <TabsTrigger value="url">
                  <Link2 className="h-3.5 w-3.5" /> From URL
                </TabsTrigger>
              </TabsList>

              <TabsContent value="paste" className="space-y-2">
                <Label htmlFor="egg-json">Egg document</Label>
                <Textarea
                  id="egg-json"
                  value={paste}
                  onChange={(event) => setPaste(event.target.value)}
                  placeholder={'{\n  "name": "Paper",\n  "author": "support@pterodactyl.io",\n  "startup": "java -jar {{SERVER_JARFILE}}",\n  …\n}'}
                  className="min-h-[320px] font-mono text-[11px] leading-relaxed"
                  spellCheck={false}
                />
                <div className="flex items-center justify-between gap-2 text-[10.5px]">
                  <span className="text-neutral-600">
                    Accepts one egg, an array of eggs, or a Pterodactyl collection
                    (<code className="text-neutral-500">{'{"eggs":[...]}'}</code>).
                  </span>
                  {pasteCheck ? (
                    pasteCheck.error ? (
                      <span className="text-red-400">{pasteCheck.error}</span>
                    ) : (
                      <span className="text-emerald-400">
                        Valid JSON · {pasteCheck.count} {pasteCheck.count === 1 ? "document" : "documents"}
                      </span>
                    )
                  ) : null}
                </div>
              </TabsContent>

              <TabsContent value="files" className="space-y-3">
                <label
                  htmlFor="egg-files"
                  className="flex cursor-pointer flex-col items-center justify-center gap-2 rounded-md border border-dashed border-neutral-800 px-6 py-12 text-center transition-colors hover:border-neutral-700 hover:bg-neutral-900/30"
                >
                  <FileJson className="h-7 w-7 text-neutral-600" />
                  <span className="text-[13px] font-medium text-neutral-200">Choose JSON files</span>
                  <span className="text-[11px] text-neutral-600">
                    Each file is validated and imported separately. 4 MB per egg, 100 eggs per batch.
                  </span>
                  <input
                    id="egg-files"
                    type="file"
                    accept=".json,application/json"
                    multiple
                    className="sr-only"
                    onChange={(event) => setFiles(Array.from(event.target.files ?? []))}
                  />
                </label>

                {files.length > 0 ? (
                  <div className="space-y-1">
                    {files.map((file, index) => (
                      <div
                        key={`${file.name}-${index}`}
                        className="flex items-center justify-between gap-2 rounded border border-neutral-900 px-2.5 py-1.5"
                      >
                        <div className="flex min-w-0 items-center gap-2">
                          <FileJson className="h-3.5 w-3.5 shrink-0 text-neutral-600" />
                          <span className="truncate text-[12px] text-neutral-300">{file.name}</span>
                          <span className="shrink-0 text-[10px] text-neutral-700">
                            {formatBytes(file.size)}
                          </span>
                        </div>
                        <Button
                          variant="ghost"
                          size="icon-sm"
                          aria-label={`Remove ${file.name}`}
                          onClick={() => setFiles(files.filter((_, position) => position !== index))}
                        >
                          <X className="h-3.5 w-3.5" />
                        </Button>
                      </div>
                    ))}
                  </div>
                ) : null}
              </TabsContent>

              <TabsContent value="url" className="space-y-2">
                <Label htmlFor="egg-urls">Remote URLs</Label>
                <Textarea
                  id="egg-urls"
                  value={urls}
                  onChange={(event) => setUrls(event.target.value)}
                  placeholder={"https://raw.githubusercontent.com/parkervcp/eggs/master/game_eggs/minecraft/java/paper/egg-paper.json\nhttps://example.com/collection.json"}
                  className="min-h-[240px] font-mono text-[11px] leading-relaxed"
                  spellCheck={false}
                />
                <p className="text-[10.5px] text-neutral-600">
                  One https URL per line. Private, loopback and link-local hosts are rejected. Collection
                  files expand into every egg they contain; Blooming saves the source URL for auditing.
                </p>
                {urlCount > 0 ? (
                  <div className="text-[10.5px] text-neutral-500">{urlCount} URL(s) queued</div>
                ) : null}
              </TabsContent>
            </Tabs>
          </CardContent>
        </Card>

        <div className="space-y-4">
          <Card>
            <CardHeader>
              <CardTitle>Import options</CardTitle>
              <CardDescription>Applied to every egg in this run.</CardDescription>
            </CardHeader>
            <CardContent className="space-y-3.5">
              <div className="space-y-1.5">
                <Label>Category</Label>
                <Select value={categoryId} onValueChange={setCategoryId}>
                  <SelectTrigger>
                    <SelectValue placeholder="Auto-detect" />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="none">Auto-detect</SelectItem>
                    {categories.data?.map((category) => (
                      <SelectItem key={category.id} value={category.id}>
                        {category.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>

              <div className="space-y-1.5">
                <Label>Collection</Label>
                <Select value={collectionId} onValueChange={setCollectionId}>
                  <SelectTrigger>
                    <SelectValue placeholder="None" />
                  </SelectTrigger>
                  <SelectContent>
                    <SelectItem value="none">None / create below</SelectItem>
                    {collections.data?.map((collection) => (
                      <SelectItem key={collection.id} value={collection.id}>
                        {collection.name}
                      </SelectItem>
                    ))}
                  </SelectContent>
                </Select>
              </div>

              <div className="space-y-1.5">
                <Label htmlFor="collection-name">New collection name</Label>
                <Input
                  id="collection-name"
                  value={collectionName}
                  onChange={(event) => setCollectionName(event.target.value)}
                  placeholder="parkervcp/eggs"
                  disabled={collectionId !== "none"}
                />
                <p className="text-[10px] text-neutral-700">
                  Ignored when an existing collection is selected. URL imports default to the file name.
                </p>
              </div>

              <label className="flex items-start gap-2.5 rounded border border-neutral-900 px-2.5 py-2">
                <Checkbox
                  checked={force}
                  onCheckedChange={(checked) => setForce(checked === true)}
                  className="mt-0.5"
                />
                <span>
                  <span className="block text-[12px] text-neutral-200">Replace duplicates</span>
                  <span className="block text-[10px] leading-relaxed text-neutral-600">
                    Import even when an egg with identical content already exists.
                  </span>
                </span>
              </label>

              <Button className="w-full justify-between" disabled={submitting} onClick={() => void runImport()}>
                <span>{submitting ? "Importing…" : "Start import"}</span>
                {submitting ? <Spinner className="border-primary-foreground/30 border-t-primary-foreground" /> : <Upload className="h-4 w-4" />}
              </Button>
              {progress ? <p className="text-center text-[10.5px] text-neutral-500">{progress}</p> : null}
              {error ? <ErrorNotice message={error} /> : null}
            </CardContent>
          </Card>

          <div className="rounded-md border border-neutral-900 px-3 py-2.5 text-[10.5px] leading-relaxed text-neutral-600">
            Empty collection names and duplicate content are handled server-side. Variables, startup
            commands and config files are parsed before anything is written.
          </div>
        </div>
      </div>

      {result && counts ? (
        <div className="mt-6 space-y-4">
          <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
            <Stat label="Imported" value={counts.imported} hint="Added to the library" />
            <Stat label="Duplicates" value={counts.duplicates} hint="Skipped unless forced" />
            <Stat label="Failed" value={counts.failed} hint="See error details" />
            <Stat label="Warnings" value={counts.warnings} hint="Non-blocking issues" />
          </div>

          {result.imported.length > 0 ? (
            <Card>
              <CardHeader>
                <CardTitle className="flex items-center gap-2">
                  <CheckCircle2 className="h-4 w-4 text-emerald-400" /> Imported eggs
                </CardTitle>
              </CardHeader>
              <CardContent className="space-y-1.5">
                {result.imported.map((egg) => (
                  <div
                    key={egg.id}
                    className="flex items-center justify-between gap-2 rounded border border-neutral-900 px-3 py-2"
                  >
                    <div className="min-w-0">
                      <div className="truncate text-[12px] text-neutral-200">{egg.name}</div>
                      <div className="truncate text-[10.5px] text-neutral-600">
                        {egg.author || "Unknown author"} · {egg.variables} variables ·{" "}
                        {Object.keys(egg.docker_images).length} images
                      </div>
                    </div>
                    <Link
                      to={`/admin/eggs/${egg.id}`}
                      className={cn(buttonVariants({ variant: "secondary", size: "sm" }), "shrink-0 gap-1.5")}
                    >
                      Edit <ArrowRight className="h-3.5 w-3.5" />
                    </Link>
                  </div>
                ))}
              </CardContent>
            </Card>
          ) : null}

          {result.duplicates.length > 0 ? (
            <Card>
              <CardHeader>
                <CardTitle>Duplicates skipped</CardTitle>
                <CardDescription>
                  These eggs already exist. Enable “Replace duplicates” and import again to add them.
                </CardDescription>
              </CardHeader>
              <CardContent className="space-y-1.5">
                {result.duplicates.map((duplicate, index) => (
                  <div
                    key={`${duplicate.existing_id}-${index}`}
                    className="flex items-center justify-between gap-2 rounded border border-neutral-900 px-3 py-2"
                  >
                    <div className="min-w-0">
                      <div className="truncate text-[12px] text-neutral-300">{duplicate.name}</div>
                      <div className="text-[10.5px] text-neutral-600">
                        Existing: {duplicate.existing_name}
                      </div>
                    </div>
                    <Link
                      to={`/admin/eggs/${duplicate.existing_id}`}
                      className={buttonVariants({ variant: "ghost", size: "sm" })}
                    >
                      Open existing
                    </Link>
                  </div>
                ))}
              </CardContent>
            </Card>
          ) : null}

          {result.failed.length > 0 ? (
            <Card className="border-red-900/40">
              <CardHeader>
                <CardTitle className="flex items-center gap-2">
                  <AlertTriangle className="h-4 w-4 text-red-400" /> Failed documents
                </CardTitle>
              </CardHeader>
              <CardContent className="space-y-2">
                {result.failed.map((failure, index) => (
                  <div key={`${failure.name ?? "document"}-${index}`} className="rounded border border-neutral-900 px-3 py-2">
                    <div className="text-[12px] text-neutral-200">{failure.name ?? "Unnamed document"}</div>
                    <ul className="mt-1 space-y-0.5">
                      {failure.errors.map((message, position) => (
                        <li key={position} className="text-[10.5px] leading-relaxed text-red-300">
                          {message}
                        </li>
                      ))}
                    </ul>
                  </div>
                ))}
              </CardContent>
            </Card>
          ) : null}

          {result.warnings.length > 0 ? (
            <Card>
              <CardHeader>
                <CardTitle className="flex items-center gap-2">
                  <AlertTriangle className="h-4 w-4 text-amber-400" /> Warnings
                </CardTitle>
                <CardDescription>Imported, but worth reviewing in the editor.</CardDescription>
              </CardHeader>
              <CardContent className="space-y-2">
                {result.warnings.map((warning, index) => (
                  <div key={`${warning.name}-${index}`} className="rounded border border-neutral-900 px-3 py-2">
                    <div className="flex items-center gap-2 text-[12px] text-neutral-200">
                      {warning.name}
                      <Badge variant="warning">{warning.warnings.length}</Badge>
                    </div>
                    <ul className="mt-1 space-y-0.5">
                      {warning.warnings.map((message, position) => (
                        <li key={position} className="text-[10.5px] leading-relaxed text-amber-300/90">
                          {message}
                        </li>
                      ))}
                    </ul>
                  </div>
                ))}
              </CardContent>
            </Card>
          ) : null}

          {counts.imported === 0 && counts.duplicates === 0 && counts.failed === 0 ? (
            <EmptyState
              title="Nothing was imported"
              description="The server did not report any eggs. Check the document and try again."
            />
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
