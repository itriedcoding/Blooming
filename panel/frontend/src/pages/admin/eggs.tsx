import { useEffect, useState } from "react";
import { Link } from "react-router-dom";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Download, Package, Pencil, Plus, Tags, Trash2, Upload } from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import type { EggSummary } from "@/lib/types";
import { cn, formatRelative } from "@/lib/utils";
import { Button, buttonVariants } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Badge } from "@/components/ui/badge";
import { Skeleton } from "@/components/ui/skeleton";
import {
  Dialog,
  DialogContent,
  DialogDescription,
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
  PageHeader,
  Pagination,
  SearchField,
} from "@/components/common";

function sourceLabel(source: string): string {
  switch (source) {
    case "url":
      return "Remote";
    case "upload":
      return "Uploaded";
    case "seed":
    case "builtin":
      return "Bundled";
    default:
      return source || "Imported";
  }
}

function errorText(error: unknown): string {
  if (error instanceof ApiError) return error.message;
  return "Something went wrong. Please try again.";
}

export default function EggsPage() {
  const queryClient = useQueryClient();
  const [page, setPage] = useState(1);
  const [search, setSearch] = useState("");
  const [query, setQuery] = useState("");
  const [categoryId, setCategoryId] = useState("all");
  const [manageOpen, setManageOpen] = useState(false);
  const [newCategory, setNewCategory] = useState("");
  const [newCollection, setNewCollection] = useState("");

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setQuery(search.trim());
      setPage(1);
    }, 300);
    return () => window.clearTimeout(timer);
  }, [search]);

  const eggs = useQuery({
    queryKey: ["eggs", page, query, categoryId],
    queryFn: async () =>
      api.admin.eggs({
        page,
        per_page: 24,
        search: query || undefined,
        category_id: categoryId === "all" ? undefined : categoryId,
      }),
  });

  const categories = useQuery({
    queryKey: ["egg-categories"],
    queryFn: async () => (await api.admin.categories()).data,
  });

  const collections = useQuery({
    queryKey: ["egg-collections"],
    queryFn: async () => (await api.admin.collections()).data,
  });

  const refreshTaxonomy = () => {
    void queryClient.invalidateQueries({ queryKey: ["egg-categories"] });
    void queryClient.invalidateQueries({ queryKey: ["egg-collections"] });
    void queryClient.invalidateQueries({ queryKey: ["eggs"] });
  };

  const deleteEgg = useMutation({
    mutationFn: (id: string) => api.admin.deleteEgg(id),
    onSuccess: () => {
      toast.success("Egg deleted");
      void queryClient.invalidateQueries({ queryKey: ["eggs"] });
      void queryClient.invalidateQueries({ queryKey: ["egg-categories"] });
      void queryClient.invalidateQueries({ queryKey: ["egg-collections"] });
    },
    onError: (error) => toast.error(errorText(error)),
  });

  const createCategory = useMutation({
    mutationFn: () => api.admin.createCategory({ name: newCategory.trim() }),
    onSuccess: () => {
      toast.success("Category created");
      setNewCategory("");
      refreshTaxonomy();
    },
    onError: (error) => toast.error(errorText(error)),
  });

  const removeCategory = useMutation({
    mutationFn: (id: string) => api.admin.deleteCategory(id),
    onSuccess: () => {
      toast.success("Category deleted");
      refreshTaxonomy();
    },
    onError: (error) => toast.error(errorText(error)),
  });

  const createCollection = useMutation({
    mutationFn: () => api.admin.createCollection({ name: newCollection.trim() }),
    onSuccess: () => {
      toast.success("Collection created");
      setNewCollection("");
      refreshTaxonomy();
    },
    onError: (error) => toast.error(errorText(error)),
  });

  const removeCollection = useMutation({
    mutationFn: (id: string) => api.admin.deleteCollection(id),
    onSuccess: () => {
      toast.success("Collection deleted");
      refreshTaxonomy();
    },
    onError: (error) => toast.error(errorText(error)),
  });

  const list = eggs.data?.data ?? [];
  const meta = eggs.data?.meta;

  return (
    <div>
      <PageHeader
        eyebrow="Administration"
        title="Egg library"
        description="Every importable runtime template. Eggs are normalized on import, validated, and stored with their original document for lossless export."
        actions={
          <>
            <Button variant="secondary" size="sm" onClick={() => setManageOpen(true)}>
              <Tags className="h-3.5 w-3.5" /> Manage tags
            </Button>
            <Link to="/admin/eggs/import" className={cn(buttonVariants({ size: "sm" }), "gap-1.5")}>
              <Upload className="h-3.5 w-3.5" /> Import eggs
            </Link>
          </>
        }
      />

      <div className="mb-4 flex flex-col gap-2 sm:flex-row sm:items-center sm:justify-between">
        <div className="flex flex-1 items-center gap-2">
          <SearchField
            value={search}
            onChange={setSearch}
            placeholder="Search by name, author or description…"
            className="w-full sm:max-w-xs"
          />
          <Select
            value={categoryId}
            onValueChange={(value) => {
              setCategoryId(value);
              setPage(1);
            }}
          >
            <SelectTrigger className="h-8 w-[170px] text-xs">
              <SelectValue placeholder="All categories" />
            </SelectTrigger>
            <SelectContent>
              <SelectItem value="all">All categories</SelectItem>
              {categories.data?.map((category) => (
                <SelectItem key={category.id} value={category.id}>
                  {category.name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </div>
        <div className="text-[11px] text-neutral-600">
          {meta ? `${meta.total} ${meta.total === 1 ? "egg" : "eggs"}` : "Loading…"}
        </div>
      </div>

      {eggs.isError ? (
        <ErrorNotice message={errorText(eggs.error)} />
      ) : eggs.isLoading ? (
        <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {Array.from({ length: 6 }).map((_, index) => (
            <Card key={index}>
              <CardContent className="space-y-3 p-4">
                <Skeleton className="h-4 w-40" />
                <Skeleton className="h-3 w-full" />
                <Skeleton className="h-3 w-2/3" />
                <Skeleton className="h-8 w-full" />
              </CardContent>
            </Card>
          ))}
        </div>
      ) : list.length === 0 ? (
        <EmptyState
          icon={<Package className="h-7 w-7" />}
          title={query || categoryId !== "all" ? "No eggs match this filter" : "The egg library is empty"}
          description={
            query || categoryId !== "all"
              ? "Try a different search term or category, or import a Pterodactyl egg."
              : "Import Pterodactyl eggs one at a time, in bulk, or straight from a GitHub raw URL."
          }
          action={
            <Link to="/admin/eggs/import" className={buttonVariants({ size: "sm" })}>
              <Upload className="h-3.5 w-3.5" /> Import eggs
            </Link>
          }
        />
      ) : (
        <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-3">
          {list.map((egg) => (
            <EggCard
              key={egg.id}
              egg={egg}
              deleting={deleteEgg.isPending && deleteEgg.variables === egg.id}
              onDelete={() => deleteEgg.mutate(egg.id)}
            />
          ))}
        </div>
      )}

      {meta && meta.total > 0 ? (
        <div className="mt-4 rounded-md border border-neutral-900">
          <Pagination page={meta.page} pages={meta.pages} total={meta.total} onPage={setPage} />
        </div>
      ) : null}

      <Dialog open={manageOpen} onOpenChange={setManageOpen}>
        <DialogContent className="max-w-2xl">
          <DialogHeader>
            <DialogTitle>Categories & collections</DialogTitle>
            <DialogDescription>
              Categories group eggs by game or workload. Collections track where a batch of eggs came
              from. Deleting one leaves its eggs intact.
            </DialogDescription>
          </DialogHeader>

          <div className="grid gap-5 sm:grid-cols-2">
            <section className="space-y-2">
              <div className="text-[10px] uppercase tracking-[0.1em] text-neutral-600">Categories</div>
              <form
                className="flex gap-1.5"
                onSubmit={(event) => {
                  event.preventDefault();
                  if (!newCategory.trim()) return;
                  createCategory.mutate();
                }}
              >
                <Input
                  value={newCategory}
                  onChange={(event) => setNewCategory(event.target.value)}
                  placeholder="New category"
                  className="h-8 text-xs"
                />
                <Button
                  type="submit"
                  size="icon-sm"
                  variant="secondary"
                  disabled={!newCategory.trim() || createCategory.isPending}
                  aria-label="Create category"
                >
                  <Plus className="h-3.5 w-3.5" />
                </Button>
              </form>
              <div className="max-h-56 space-y-1 overflow-y-auto pr-1">
                {categories.data?.length ? (
                  categories.data.map((category) => (
                    <TaxonomyRow
                      key={category.id}
                      name={category.name}
                      count={category.eggs ?? 0}
                      pending={removeCategory.isPending && removeCategory.variables === category.id}
                      onDelete={() => removeCategory.mutate(category.id)}
                    />
                  ))
                ) : (
                  <p className="py-2 text-[11px] text-neutral-600">No categories yet.</p>
                )}
              </div>
            </section>

            <section className="space-y-2">
              <div className="text-[10px] uppercase tracking-[0.1em] text-neutral-600">Collections</div>
              <form
                className="flex gap-1.5"
                onSubmit={(event) => {
                  event.preventDefault();
                  if (!newCollection.trim()) return;
                  createCollection.mutate();
                }}
              >
                <Input
                  value={newCollection}
                  onChange={(event) => setNewCollection(event.target.value)}
                  placeholder="New collection"
                  className="h-8 text-xs"
                />
                <Button
                  type="submit"
                  size="icon-sm"
                  variant="secondary"
                  disabled={!newCollection.trim() || createCollection.isPending}
                  aria-label="Create collection"
                >
                  <Plus className="h-3.5 w-3.5" />
                </Button>
              </form>
              <div className="max-h-56 space-y-1 overflow-y-auto pr-1">
                {collections.data?.length ? (
                  collections.data.map((collection) => (
                    <TaxonomyRow
                      key={collection.id}
                      name={collection.name}
                      count={collection.eggs ?? 0}
                      pending={removeCollection.isPending && removeCollection.variables === collection.id}
                      onDelete={() => removeCollection.mutate(collection.id)}
                    />
                  ))
                ) : (
                  <p className="py-2 text-[11px] text-neutral-600">No collections yet.</p>
                )}
              </div>
            </section>
          </div>
        </DialogContent>
      </Dialog>
    </div>
  );
}

function EggCard({
  egg,
  deleting,
  onDelete,
}: {
  egg: EggSummary;
  deleting: boolean;
  onDelete: () => void;
}) {
  return (
    <Card className="flex flex-col transition-colors hover:border-neutral-700">
      <CardContent className="flex flex-1 flex-col p-4">
        <div className="flex items-start gap-2.5">
          <span className="mt-0.5 flex h-8 w-8 shrink-0 items-center justify-center rounded border border-neutral-800 bg-neutral-900">
            <Package className="h-3.5 w-3.5 text-neutral-400" />
          </span>
          <div className="min-w-0 flex-1">
            <div className="flex items-start justify-between gap-2">
              <Link
                to={`/admin/eggs/${egg.id}`}
                className="truncate text-[13px] font-medium text-neutral-100 hover:underline"
              >
                {egg.name}
              </Link>
              <Badge variant="outline" className="shrink-0">
                {sourceLabel(egg.source)}
              </Badge>
            </div>
            <div className="truncate text-[10.5px] text-neutral-600">by {egg.author || "Unknown"}</div>
          </div>
        </div>

        <p className="mt-3 line-clamp-2 min-h-[32px] text-[11.5px] leading-relaxed text-neutral-500">
          {egg.description || "No description provided."}
        </p>

        <div className="mt-2 flex flex-wrap gap-1">
          {egg.category ? <Badge variant="default">{egg.category}</Badge> : null}
          {egg.collection ? <Badge variant="muted">{egg.collection}</Badge> : null}
          {egg.features.slice(0, 2).map((feature) => (
            <Badge key={feature} variant="muted">
              {feature}
            </Badge>
          ))}
        </div>

        <div className="mt-3 grid grid-cols-3 gap-px overflow-hidden rounded border border-neutral-900 bg-neutral-900">
          <div className="bg-background px-2 py-1.5">
            <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-700">Variables</div>
            <div className="tabular text-[12px] text-neutral-300">{egg.variable_count}</div>
          </div>
          <div className="bg-background px-2 py-1.5">
            <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-700">Servers</div>
            <div className="tabular text-[12px] text-neutral-300">{egg.server_count}</div>
          </div>
          <div className="bg-background px-2 py-1.5">
            <div className="text-[9px] uppercase tracking-[0.08em] text-neutral-700">Images</div>
            <div className="tabular text-[12px] text-neutral-300">
              {Object.keys(egg.docker_images).length}
            </div>
          </div>
        </div>

        <div className="mt-auto flex items-center justify-between gap-2 pt-3">
          <span className="text-[10px] text-neutral-700">Updated {formatRelative(egg.updated_at)}</span>
          <div className="flex items-center gap-1">
            <Link
              to={`/admin/eggs/${egg.id}`}
              className={cn(buttonVariants({ variant: "secondary", size: "icon-sm" }))}
              aria-label={`Edit ${egg.name}`}
            >
              <Pencil className="h-3.5 w-3.5" />
            </Link>
            <a
              href={api.admin.exportUrl(egg.id)}
              download
              className={cn(buttonVariants({ variant: "ghost", size: "icon-sm" }))}
              aria-label={`Export ${egg.name}`}
            >
              <Download className="h-3.5 w-3.5" />
            </a>
            <ConfirmDialog
              title="Delete egg"
              description={`“${egg.name}” will be removed from the library. This cannot be undone.`}
              confirmLabel="Delete egg"
              pending={deleting}
              onConfirm={onDelete}
              trigger={
                <Button variant="ghost" size="icon-sm" aria-label={`Delete ${egg.name}`}>
                  <Trash2 className="h-3.5 w-3.5" />
                </Button>
              }
            />
          </div>
        </div>
      </CardContent>
    </Card>
  );
}

function TaxonomyRow({
  name,
  count,
  pending,
  onDelete,
}: {
  name: string;
  count: number;
  pending: boolean;
  onDelete: () => void;
}) {
  return (
    <div className="flex items-center justify-between gap-2 rounded border border-neutral-900 px-2.5 py-1.5">
      <div className="min-w-0">
        <div className="truncate text-[12px] text-neutral-300">{name}</div>
        <div className="text-[10px] text-neutral-700">
          {count} {count === 1 ? "egg" : "eggs"}
        </div>
      </div>
      <ConfirmDialog
        title="Delete tag"
        description={`Delete “${name}”? Eggs keep their other metadata.`}
        confirmLabel="Delete"
        pending={pending}
        onConfirm={onDelete}
        trigger={
          <Button variant="ghost" size="icon-sm" aria-label={`Delete ${name}`}>
            <Trash2 className="h-3.5 w-3.5" />
          </Button>
        }
      />
    </div>
  );
}

