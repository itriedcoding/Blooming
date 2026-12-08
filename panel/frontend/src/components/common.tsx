import { useState, type ReactNode } from "react";
import { AlertCircle, Check, Copy, Search } from "lucide-react";
import { toast } from "sonner";
import { cn, formatBytes, percent, statusMeta } from "@/lib/utils";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  AlertDialogTrigger,
} from "@/components/ui/alert-dialog";
import { Skeleton } from "@/components/ui/skeleton";

export function PageHeader({
  title,
  description,
  actions,
  eyebrow,
}: {
  title: string;
  description?: string;
  actions?: ReactNode;
  eyebrow?: string;
}) {
  return (
    <div className="mb-6 flex flex-col gap-3 sm:flex-row sm:items-end sm:justify-between">
      <div className="min-w-0">
        {eyebrow ? (
          <div className="mb-1 text-[10px] font-medium uppercase tracking-[0.14em] text-neutral-600">
            {eyebrow}
          </div>
        ) : null}
        <h1 className="truncate text-[22px] font-medium tracking-tight text-neutral-50">{title}</h1>
        {description ? (
          <p className="mt-1 max-w-2xl text-[13px] leading-relaxed text-neutral-500">{description}</p>
        ) : null}
      </div>
      {actions ? <div className="flex shrink-0 flex-wrap items-center gap-2">{actions}</div> : null}
    </div>
  );
}

export function StatusBadge({ status, className }: { status: string; className?: string }) {
  const meta = statusMeta(status);
  const dot = {
    success: "bg-emerald-400",
    warning: "bg-amber-400",
    danger: "bg-red-400",
    info: "bg-sky-400",
    neutral: "bg-neutral-500",
  }[meta.tone];
  return (
    <Badge variant={meta.tone === "neutral" ? "outline" : meta.tone} className={className}>
      <span className={cn("h-1 w-1 rounded-full", dot)} />
      {meta.label}
    </Badge>
  );
}

export function Meter({
  label,
  value,
  total,
  detail,
  className,
}: {
  label: string;
  value: number;
  total: number;
  detail?: string;
  className?: string;
}) {
  const ratio = percent(value, total);
  return (
    <div className={cn("space-y-1.5", className)}>
      <div className="flex items-baseline justify-between gap-2">
        <span className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">{label}</span>
        <span className="tabular text-[11px] text-neutral-400">{detail ?? `${ratio.toFixed(0)}%`}</span>
      </div>
      <div className="h-1 overflow-hidden rounded-full bg-neutral-900">
        <div
          className={cn(
            "h-full rounded-full transition-all duration-500",
            ratio > 90 ? "bg-red-500" : ratio > 70 ? "bg-amber-400" : "bg-neutral-300",
          )}
          style={{ width: `${ratio}%` }}
        />
      </div>
    </div>
  );
}

export function EmptyState({
  icon,
  title,
  description,
  action,
}: {
  icon?: ReactNode;
  title: string;
  description?: string;
  action?: ReactNode;
}) {
  return (
    <div className="flex flex-col items-center justify-center rounded-md border border-dashed border-neutral-800 px-6 py-14 text-center">
      {icon ? <div className="mb-3 text-neutral-600">{icon}</div> : null}
      <div className="text-sm font-medium text-neutral-200">{title}</div>
      {description ? (
        <div className="mt-1 max-w-md text-xs leading-relaxed text-neutral-500">{description}</div>
      ) : null}
      {action ? <div className="mt-4">{action}</div> : null}
    </div>
  );
}

export function Spinner({ className }: { className?: string }) {
  return (
    <span
      className={cn(
        "inline-block h-3.5 w-3.5 animate-spin rounded-full border border-neutral-700 border-t-neutral-200",
        className,
      )}
    />
  );
}

export function CopyButton({
  value,
  label = "Copy",
  className,
}: {
  value: string;
  label?: string;
  className?: string;
}) {
  const [copied, setCopied] = useState(false);
  return (
    <Button
      variant="secondary"
      size="sm"
      className={className}
      onClick={async () => {
        try {
          await navigator.clipboard.writeText(value);
          setCopied(true);
          toast.success("Copied to clipboard");
          setTimeout(() => setCopied(false), 1500);
        } catch {
          toast.error("Clipboard is not available");
        }
      }}
    >
      {copied ? <Check className="h-3.5 w-3.5" /> : <Copy className="h-3.5 w-3.5" />}
      {label}
    </Button>
  );
}

export function ConfirmDialog({
  trigger,
  title,
  description,
  confirmLabel = "Confirm",
  onConfirm,
  destructive = true,
  pending = false,
}: {
  trigger: ReactNode;
  title: string;
  description: string;
  confirmLabel?: string;
  onConfirm: () => void;
  destructive?: boolean;
  pending?: boolean;
}) {
  const [open, setOpen] = useState(false);
  return (
    <AlertDialog open={open} onOpenChange={setOpen}>
      <AlertDialogTrigger asChild>{trigger}</AlertDialogTrigger>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>Cancel</AlertDialogCancel>
          <AlertDialogAction
            disabled={pending}
            className={
              destructive
                ? "bg-red-600 text-white hover:bg-red-500"
                : "bg-primary text-primary-foreground hover:bg-primary/90"
            }
            onClick={(event) => {
              event.preventDefault();
              onConfirm();
              setOpen(false);
            }}
          >
            {confirmLabel}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}

export function SearchField({
  value,
  onChange,
  placeholder = "Search…",
  className,
}: {
  value: string;
  onChange: (value: string) => void;
  placeholder?: string;
  className?: string;
}) {
  return (
    <div className={cn("relative", className)}>
      <Search className="pointer-events-none absolute left-2.5 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-neutral-600" />
      <Input
        value={value}
        onChange={(event) => onChange(event.target.value)}
        placeholder={placeholder}
        className="h-8 pl-8 text-xs"
      />
    </div>
  );
}

export function Pagination({
  page,
  pages,
  total,
  onPage,
}: {
  page: number;
  pages: number;
  total: number;
  onPage: (page: number) => void;
}) {
  return (
    <div className="flex items-center justify-between gap-3 border-t border-neutral-900 px-3 py-2.5 text-xs text-neutral-500">
      <span className="tabular">
        {total} {total === 1 ? "entry" : "entries"}
      </span>
      <div className="flex items-center gap-1">
        <Button
          variant="ghost"
          size="sm"
          disabled={page <= 1}
          onClick={() => onPage(page - 1)}
          className="h-7 px-2"
        >
          Previous
        </Button>
        <span className="tabular px-2 text-neutral-400">
          {page} / {Math.max(pages, 1)}
        </span>
        <Button
          variant="ghost"
          size="sm"
          disabled={page >= pages}
          onClick={() => onPage(page + 1)}
          className="h-7 px-2"
        >
          Next
        </Button>
      </div>
    </div>
  );
}

export function ErrorNotice({ message }: { message: string }) {
  return (
    <div className="flex items-start gap-2 rounded-md border border-red-900/60 bg-red-950/20 px-3 py-2 text-xs leading-relaxed text-red-300">
      <AlertCircle className="mt-0.5 h-3.5 w-3.5 shrink-0" />
      <span>{message}</span>
    </div>
  );
}

export function LoadingTable({ rows = 5, columns = 4 }: { rows?: number; columns?: number }) {
  return (
    <div className="space-y-2 p-3">
      {Array.from({ length: rows }).map((_, row) => (
        <div key={row} className="flex items-center gap-4">
          {Array.from({ length: columns }).map((__, column) => (
            <Skeleton key={column} className={cn("h-4", column === 0 ? "w-40" : "w-24")} />
          ))}
        </div>
      ))}
    </div>
  );
}

export function Stat({
  label,
  value,
  hint,
}: {
  label: string;
  value: ReactNode;
  hint?: ReactNode;
}) {
  return (
    <div className="rounded-md border border-neutral-800/80 bg-neutral-950/40 px-4 py-3">
      <div className="text-[10px] uppercase tracking-[0.1em] text-neutral-600">{label}</div>
      <div className="tabular mt-1 text-[20px] font-medium leading-none tracking-tight text-neutral-100">
        {value}
      </div>
      {hint ? <div className="mt-1.5 text-[11px] text-neutral-500">{hint}</div> : null}
    </div>
  );
}

export function usageDetail(used: number, total: number): string {
  return `${formatBytes(used)} / ${formatBytes(total)}`;
}
