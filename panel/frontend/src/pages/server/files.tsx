import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ChevronRight,
  Download,
  File as FileIcon,
  FileArchive,
  Folder,
  FolderPlus,
  MoreHorizontal,
  Pencil,
  RefreshCw,
  Search,
  Trash2,
  Upload,
  ArrowUp,
} from "lucide-react";
import { toast } from "sonner";
import { api, ApiError } from "@/lib/api";
import { cn, formatBytes, formatRelative } from "@/lib/utils";
import type { FileEntry } from "@/lib/types";
import { Button } from "@/components/ui/button";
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
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table";
import {
  ConfirmDialog,
  EmptyState,
  ErrorNotice,
  LoadingTable,
  Spinner,
} from "@/components/common";
import { useServer } from "./layout";

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "The request failed.";
}

function joinPath(directory: string, name: string): string {
  return directory === "/" ? `/${name}` : `${directory.replace(/\/+$/, "")}/${name}`;
}

function isArchive(name: string): boolean {
  return /\.(zip|tar|tar\.gz|tgz|tar\.bz2|tar\.xz|gz)$/i.test(name);
}

export default function FilesPage() {
  const { server, can } = useServer();
  const uuid = server.uuid;
  const queryClient = useQueryClient();

  const [path, setPath] = useState("/");
  const [selected, setSelected] = useState<string[]>([]);
  const [uploading, setUploading] = useState(false);
  const [uploadPercent, setUploadPercent] = useState(0);
  const fileInput = useRef<HTMLInputElement>(null);

  const [folderOpen, setFolderOpen] = useState(false);
  const [folderName, setFolderName] = useState("");

  const [renameTarget, setRenameTarget] = useState<FileEntry | null>(null);
  const [renameName, setRenameName] = useState("");

  const [chmodTarget, setChmodTarget] = useState<FileEntry | null>(null);
  const [chmodMode, setChmodMode] = useState("644");

  const [archiveName, setArchiveName] = useState(`archive-${Date.now()}.zip`);

  const [editing, setEditing] = useState<FileEntry | null>(null);
  const [editorContent, setEditorContent] = useState("");
  const [pendingDelete, setPendingDelete] = useState<string[] | null>(null);

  const [searchText, setSearchText] = useState("");
  const [searchSubmitted, setSearchSubmitted] = useState("");
  const searchResults = useQuery({
    queryKey: ["file-search", uuid, searchSubmitted],
    queryFn: async () => (await api.files.search(uuid, searchSubmitted)).data,
    enabled: searchSubmitted.trim().length >= 2,
  });

  const openSearchResult = (result: { name: string; path: string; directory: boolean; size: number }) => {
    setSearchSubmitted("");
    setSearchText("");
    if (result.directory) {
      navigate(result.path);
      return;
    }
    const parent = result.path.slice(0, result.path.lastIndexOf("/")) || "/";
    navigate(parent);
    setEditing({
      name: result.name,
      size: result.size,
      directory: false,
      mode: "",
      modified_at: "",
    });
  };

  const files = useQuery({
    queryKey: ["files", uuid, path],
    queryFn: async () => (await api.files.list(uuid, path)).data,
    enabled: Boolean(uuid),
  });

  const contents = useQuery({
    queryKey: ["file-contents", uuid, editing?.name],
    queryFn: async () => (await api.files.contents(uuid, joinPath(path, editing?.name ?? ""))).data,
    enabled: Boolean(editing),
  });

  useEffect(() => {
    if (contents.data) setEditorContent(contents.data.content);
  }, [contents.data, editing?.name]);

  useEffect(() => {
    setSelected([]);
  }, [path]);

  const refresh = () => {
    void queryClient.invalidateQueries({ queryKey: ["files", uuid] });
    void queryClient.invalidateQueries({ queryKey: ["server", uuid] });
  };

  const mkdir = useMutation({
    mutationFn: () => api.files.mkdir(uuid, path, folderName.trim()),
    onSuccess: () => {
      toast.success("Folder created");
      setFolderOpen(false);
      setFolderName("");
      refresh();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const rename = useMutation({
    mutationFn: () =>
      api.files.rename(
        uuid,
        joinPath(path, renameTarget?.name ?? ""),
        joinPath(path, renameName.trim()),
      ),
    onSuccess: () => {
      toast.success("Renamed");
      setRenameTarget(null);
      refresh();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const chmod = useMutation({
    mutationFn: () => api.files.chmod(uuid, joinPath(path, chmodTarget?.name ?? ""), chmodMode),
    onSuccess: () => {
      toast.success("Permissions updated");
      setChmodTarget(null);
      refresh();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const remove = useMutation({
    mutationFn: (paths: string[]) => api.files.remove(uuid, paths),
    onSuccess: (_result, paths) => {
      toast.success(`Deleted ${paths.length} item${paths.length === 1 ? "" : "s"}`);
      setSelected([]);
      setPendingDelete(null);
      refresh();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const compress = useMutation({
    mutationFn: () => api.files.compress(uuid, selected, archiveName.trim()),
    onSuccess: () => {
      toast.success("Archive created");
      setSelected([]);
      setArchiveName(`archive-${Date.now()}.zip`);
      refresh();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const decompress = useMutation({
    mutationFn: (entry: FileEntry) =>
      api.files.decompress(uuid, joinPath(path, entry.name), path),
    onSuccess: () => {
      toast.success("Archive extracted");
      setSelected([]);
      refresh();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const write = useMutation({
    mutationFn: () =>
      api.files.write(uuid, joinPath(path, editing?.name ?? ""), editorContent),
    onSuccess: () => {
      toast.success("File saved");
      setEditing(null);
      refresh();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const entries = (files.data ?? [])
    .slice()
    .sort((a, b) =>
      a.directory === b.directory
        ? a.name.localeCompare(b.name)
        : a.directory
          ? -1
          : 1,
    );

  const selectedEntries = entries.filter((entry) => selected.includes(joinPath(path, entry.name)));
  const single = selectedEntries.length === 1 ? selectedEntries[0] : null;
  const allSelected = entries.length > 0 && selected.length === entries.length;

  const toggleAll = (checked: boolean) => {
    setSelected(checked ? entries.map((entry) => joinPath(path, entry.name)) : []);
  };

  const toggleOne = (entry: FileEntry, checked: boolean) => {
    const value = joinPath(path, entry.name);
    setSelected((current) =>
      checked ? [...current, value] : current.filter((item) => item !== value),
    );
  };

  const navigate = (next: string) => setPath(next || "/");

  const uploadFiles = async (fileList: FileList | null) => {
    if (!fileList || fileList.length === 0) return;
    setUploading(true);
    try {
      const list = Array.from(fileList);
      for (const file of list) {
        await api.files.upload(uuid, path, file, (loaded, total) => {
          setUploadPercent(total > 0 ? Math.round((loaded / total) * 100) : 0);
        });
      }
      toast.success(`Uploaded ${list.length} file${list.length === 1 ? "" : "s"}`);
      refresh();
    } catch (error) {
      toast.error(errorMessage(error));
    } finally {
      setUploading(false);
      setUploadPercent(0);
      if (fileInput.current) fileInput.current.value = "";
    }
  };

  const crumbs = path
    .split("/")
    .filter(Boolean)
    .map((part, index, parts) => ({
      label: part,
      target: `/${parts.slice(0, index + 1).join("/")}`,
    }));

  return (
    <div className="space-y-4">
      <div className="flex flex-col gap-3">
        <div className="flex flex-wrap items-center gap-1 text-[11px] text-neutral-500">
          <button
            type="button"
            onClick={() => navigate("/")}
            className={cn(
              "rounded px-1.5 py-0.5 transition-colors hover:bg-neutral-900 hover:text-neutral-200",
              path === "/" && "text-neutral-200",
            )}
          >
            server root
          </button>
          {crumbs.map((crumb) => (
            <span key={crumb.target} className="flex items-center gap-1">
              <ChevronRight className="h-3 w-3 text-neutral-800" />
              <button
                type="button"
                onClick={() => navigate(crumb.target)}
                className={cn(
                  "rounded px-1.5 py-0.5 transition-colors hover:bg-neutral-900 hover:text-neutral-200",
                  crumb.target === path && "text-neutral-200",
                )}
              >
                {crumb.label}
              </button>
            </span>
          ))}
        </div>

        {can("file.read") ? (
          <div className="relative max-w-md flex-1">
            <form
              onSubmit={(event) => {
                event.preventDefault();
                setSearchSubmitted(searchText.trim());
              }}
              className="relative"
            >
              <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-neutral-600" />
              <Input
                value={searchText}
                onChange={(event) => setSearchText(event.target.value)}
                placeholder="Search all files in this server…"
                className="pl-8"
              />
            </form>
            {searchSubmitted ? (
              <div className="absolute inset-x-0 top-full z-20 mt-1.5 overflow-hidden rounded-md border border-neutral-800 bg-neutral-950 shadow-xl">
                {searchResults.isLoading ? (
                  <div className="flex items-center gap-2 px-3 py-2.5 text-[11px] text-neutral-500">
                    <Spinner /> Searching…
                  </div>
                ) : searchResults.isError ? (
                  <div className="px-3 py-2.5 text-[11px] text-red-400">
                    {errorMessage(searchResults.error)}
                  </div>
                ) : (searchResults.data?.results.length ?? 0) === 0 ? (
                  <div className="px-3 py-2.5 text-[11px] text-neutral-500">
                    No files match “{searchSubmitted}”.
                  </div>
                ) : (
                  <div className="max-h-64 overflow-y-auto py-1">
                    {searchResults.data?.results.map((result) => (
                      <button
                        key={result.path}
                        type="button"
                        onClick={() => openSearchResult(result)}
                        className="flex w-full items-center gap-2 px-3 py-1.5 text-left transition-colors hover:bg-neutral-900"
                      >
                        {result.directory ? (
                          <Folder className="h-3.5 w-3.5 shrink-0 text-neutral-500" />
                        ) : (
                          <FileIcon className="h-3.5 w-3.5 shrink-0 text-neutral-500" />
                        )}
                        <span className="min-w-0 flex-1 truncate font-mono text-[11px] text-neutral-300">
                          {result.path}
                        </span>
                        <span className="shrink-0 text-[10px] text-neutral-600">
                          {result.directory ? "folder" : formatBytes(result.size)}
                        </span>
                      </button>
                    ))}
                    {searchResults.data?.truncated ? (
                      <div className="px-3 py-1.5 text-[10px] text-neutral-600">
                        Results limited to the first 100 matches.
                      </div>
                    ) : null}
                  </div>
                )}
              </div>
            ) : null}
          </div>
        ) : null}

        <div className="flex flex-wrap items-center gap-1.5">
          <Button
            variant="secondary"
            size="sm"
            disabled={path === "/"}
            onClick={() => {
              const parts = path.split("/").filter(Boolean);
              parts.pop();
              navigate(parts.length ? `/${parts.join("/")}` : "/");
            }}
          >
            <ArrowUp className="h-3.5 w-3.5" /> Up
          </Button>
          <Button variant="ghost" size="icon-sm" onClick={refresh} aria-label="Refresh files">
            <RefreshCw className={cn("h-3.5 w-3.5", files.isFetching && "animate-spin")} />
          </Button>

          <span className="mx-1 h-4 w-px bg-neutral-900" />

          {can("file.create") ? (
            <>
              <Button variant="secondary" size="sm" onClick={() => setFolderOpen(true)}>
                <FolderPlus className="h-3.5 w-3.5" /> New folder
              </Button>
              <Button
                variant="secondary"
                size="sm"
                disabled={uploading}
                onClick={() => fileInput.current?.click()}
              >
                {uploading ? <Spinner /> : <Upload className="h-3.5 w-3.5" />}
                {uploading ? `Uploading ${uploadPercent}%` : "Upload"}
              </Button>
              <input
                ref={fileInput}
                type="file"
                multiple
                className="hidden"
                onChange={(event) => void uploadFiles(event.target.files)}
              />
            </>
          ) : null}

          {can("file.read") && single && !single.directory ? (
            <Button
              variant="ghost"
              size="sm"
              onClick={() => window.location.assign(api.files.downloadUrl(uuid, joinPath(path, single.name)))}
            >
              <Download className="h-3.5 w-3.5" /> Download
            </Button>
          ) : null}

          {can("file.update") && single ? (
            <>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => {
                  setRenameTarget(single);
                  setRenameName(single.name);
                }}
              >
                <Pencil className="h-3.5 w-3.5" /> Rename
              </Button>
              <Button
                variant="ghost"
                size="sm"
                onClick={() => {
                  setChmodTarget(single);
                  setChmodMode(single.mode || "644");
                }}
              >
                Chmod
              </Button>
            </>
          ) : null}

          {can("file.archive") && single && isArchive(single.name) ? (
            <Button
              variant="ghost"
              size="sm"
              disabled={decompress.isPending}
              onClick={() => decompress.mutate(single)}
            >
              <FileArchive className="h-3.5 w-3.5" /> Extract
            </Button>
          ) : null}

          {can("file.delete") && selected.length > 0 ? (
            <ConfirmDialog
              title={`Delete ${selected.length} item${selected.length === 1 ? "" : "s"}?`}
              description="Directories are removed recursively. This cannot be undone."
              confirmLabel="Delete"
              pending={remove.isPending}
              onConfirm={() => remove.mutate(selected)}
              trigger={
                <Button variant="destructive-outline" size="sm">
                  <Trash2 className="h-3.5 w-3.5" /> Delete
                </Button>
              }
            />
          ) : null}
        </div>

        {selected.length > 0 ? (
          <div className="flex flex-wrap items-center gap-2 rounded border border-neutral-900 bg-neutral-950/60 px-3 py-2 text-[11px] text-neutral-400">
            <span className="tabular">{selected.length} selected</span>
            <span className="h-3 w-px bg-neutral-800" />
            {can("file.archive") ? (
              <>
                <Input
                  value={archiveName}
                  onChange={(event) => setArchiveName(event.target.value)}
                  placeholder="archive.zip"
                  className="h-7 w-48 text-xs"
                />
                <Button
                  variant="secondary"
                  size="sm"
                  className="h-7"
                  disabled={!archiveName.trim() || compress.isPending}
                  onClick={() => compress.mutate()}
                >
                  <FileArchive className="h-3.5 w-3.5" /> Compress
                </Button>
                <span className="text-[10px] text-neutral-600">Created in the server root</span>
              </>
            ) : null}
            <button
              type="button"
              className="ml-auto text-[10px] uppercase tracking-[0.08em] text-neutral-600 hover:text-neutral-300"
              onClick={() => setSelected([])}
            >
              Clear
            </button>
          </div>
        ) : null}
      </div>

      <div className="overflow-hidden rounded-md border border-neutral-800">
        {files.isLoading ? (
          <LoadingTable rows={6} columns={4} />
        ) : files.isError ? (
          <div className="p-3">
            <ErrorNotice message={errorMessage(files.error)} />
          </div>
        ) : entries.length === 0 ? (
          <div className="p-4">
            <EmptyState
              icon={<Folder className="h-7 w-7" />}
              title="This folder is empty"
              description={
                can("file.create") ? "Upload a file or create a folder to get started." : undefined
              }
            />
          </div>
        ) : (
          <Table>
            <TableHeader>
              <TableRow className="hover:bg-transparent">
                <TableHead className="w-9">
                  <Checkbox checked={allSelected} onCheckedChange={(checked) => toggleAll(checked === true)} />
                </TableHead>
                <TableHead>Name</TableHead>
                <TableHead className="w-28 text-right">Size</TableHead>
                <TableHead className="w-20">Mode</TableHead>
                <TableHead className="w-32">Modified</TableHead>
                <TableHead className="w-10" />
              </TableRow>
            </TableHeader>
            <TableBody>
              {entries.map((entry) => {
                const full = joinPath(path, entry.name);
                return (
                  <TableRow key={entry.name} data-state={selected.includes(full) ? "selected" : undefined}>
                    <TableCell>
                      <Checkbox
                        checked={selected.includes(full)}
                        onCheckedChange={(checked) => toggleOne(entry, checked === true)}
                      />
                    </TableCell>
                    <TableCell>
                      <button
                        type="button"
                        className="flex min-w-0 items-center gap-2 text-left"
                        onClick={() => {
                          if (entry.directory) {
                            navigate(full);
                          } else {
                            setEditing(entry);
                            setEditorContent("");
                          }
                        }}
                      >
                        {entry.directory ? (
                          <Folder className="h-3.5 w-3.5 shrink-0 text-neutral-500" />
                        ) : (
                          <FileIcon className="h-3.5 w-3.5 shrink-0 text-neutral-600" />
                        )}
                        <span className="truncate text-neutral-200 hover:underline">{entry.name}</span>
                      </button>
                    </TableCell>
                    <TableCell className="tabular text-right text-[11px] text-neutral-500">
                      {entry.directory ? "—" : formatBytes(entry.size)}
                    </TableCell>
                    <TableCell className="font-mono text-[11px] text-neutral-600">{entry.mode}</TableCell>
                    <TableCell className="text-[11px] text-neutral-600">
                      {formatRelative(entry.modified_at)}
                    </TableCell>
                    <TableCell>
                      <DropdownMenu>
                        <DropdownMenuTrigger asChild>
                          <Button variant="ghost" size="icon-sm" aria-label={`Actions for ${entry.name}`}>
                            <MoreHorizontal className="h-3.5 w-3.5" />
                          </Button>
                        </DropdownMenuTrigger>
                        <DropdownMenuContent align="end">
                          {entry.directory ? (
                            <DropdownMenuItem onSelect={() => navigate(full)}>Open folder</DropdownMenuItem>
                          ) : (
                            <DropdownMenuItem
                              onSelect={() => {
                                setEditing(entry);
                                setEditorContent("");
                              }}
                            >
                              Edit file
                            </DropdownMenuItem>
                          )}
                          {!entry.directory ? (
                            <DropdownMenuItem
                              onSelect={() =>
                                window.location.assign(api.files.downloadUrl(uuid, full))
                              }
                            >
                              Download
                            </DropdownMenuItem>
                          ) : null}
                          {can("file.update") ? (
                            <DropdownMenuItem
                              onSelect={() => {
                                setRenameTarget(entry);
                                setRenameName(entry.name);
                              }}
                            >
                              Rename
                            </DropdownMenuItem>
                          ) : null}
                          {can("file.archive") && isArchive(entry.name) ? (
                            <DropdownMenuItem onSelect={() => decompress.mutate(entry)}>
                              Extract here
                            </DropdownMenuItem>
                          ) : null}
                          {can("file.delete") ? (
                            <>
                              <DropdownMenuSeparator />
                              <DropdownMenuItem
                                className="text-red-400 focus:text-red-300"
                                onSelect={() => setPendingDelete([full])}
                              >
                                Delete
                              </DropdownMenuItem>
                            </>
                          ) : null}
                        </DropdownMenuContent>
                      </DropdownMenu>
                    </TableCell>
                  </TableRow>
                );
              })}
            </TableBody>
          </Table>
        )}
      </div>

      <Dialog open={folderOpen} onOpenChange={setFolderOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>New folder</DialogTitle>
            <DialogDescription>Create a directory inside {path}.</DialogDescription>
          </DialogHeader>
          <div className="space-y-1.5">
            <Label htmlFor="folder-name">Folder name</Label>
            <Input
              id="folder-name"
              value={folderName}
              onChange={(event) => setFolderName(event.target.value)}
              placeholder="plugins"
            />
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setFolderOpen(false)}>
              Cancel
            </Button>
            <Button disabled={!folderName.trim() || mkdir.isPending} onClick={() => mkdir.mutate()}>
              Create folder
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={renameTarget !== null}
        onOpenChange={(open) => {
          if (!open) setRenameTarget(null);
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Rename item</DialogTitle>
            <DialogDescription>Rename {renameTarget?.name} in {path}.</DialogDescription>
          </DialogHeader>
          <div className="space-y-1.5">
            <Label htmlFor="rename-name">New name</Label>
            <Input
              id="rename-name"
              value={renameName}
              onChange={(event) => setRenameName(event.target.value)}
            />
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setRenameTarget(null)}>
              Cancel
            </Button>
            <Button
              disabled={!renameName.trim() || renameName === renameTarget?.name || rename.isPending}
              onClick={() => rename.mutate()}
            >
              Rename
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={chmodTarget !== null}
        onOpenChange={(open) => {
          if (!open) setChmodTarget(null);
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Change permissions</DialogTitle>
            <DialogDescription>
              Set the octal mode for {chmodTarget?.name}. Current mode is {chmodTarget?.mode}.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-1.5">
            <Label htmlFor="chmod-mode">Octal mode</Label>
            <Input
              id="chmod-mode"
              value={chmodMode}
              onChange={(event) => setChmodMode(event.target.value)}
              placeholder="644"
              className="font-mono"
            />
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setChmodTarget(null)}>
              Cancel
            </Button>
            <Button disabled={!/^[0-7]{3,4}$/.test(chmodMode) || chmod.isPending} onClick={() => chmod.mutate()}>
              Apply
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={pendingDelete !== null}
        onOpenChange={(open) => {
          if (!open) setPendingDelete(null);
        }}
      >
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Delete item</DialogTitle>
            <DialogDescription>
              Delete {pendingDelete?.map((item) => item.split("/").pop()).join(", ")}? Directories
              are removed recursively and this cannot be undone.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setPendingDelete(null)}>
              Cancel
            </Button>
            <Button
              variant="destructive"
              disabled={remove.isPending}
              onClick={() => pendingDelete && remove.mutate(pendingDelete)}
            >
              Delete
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog
        open={editing !== null}
        onOpenChange={(open) => {
          if (!open) {
            setEditing(null);
            setEditorContent("");
          }
        }}
      >
        <DialogContent className="max-w-3xl">
          <DialogHeader>
            <DialogTitle>{editing ? joinPath(path, editing.name) : "Edit file"}</DialogTitle>
            <DialogDescription>
              {contents.isError
                ? errorMessage(contents.error)
                : "Text files up to 8 MiB. Binary files cannot be edited here."}
            </DialogDescription>
          </DialogHeader>
          {contents.isLoading ? (
            <div className="flex h-64 items-center justify-center text-xs text-neutral-500">
              <Spinner className="mr-2" /> Loading file…
            </div>
          ) : (
            <Textarea
              value={editorContent}
              onChange={(event) => setEditorContent(event.target.value)}
              className="min-h-[360px] font-mono text-xs leading-relaxed"
              spellCheck={false}
              disabled={!can("file.update")}
            />
          )}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setEditing(null)}>
              Close
            </Button>
            {can("file.update") ? (
              <Button
                disabled={write.isPending || contents.isLoading || contents.isError}
                onClick={() => write.mutate()}
              >
                Save file
              </Button>
            ) : null}
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
