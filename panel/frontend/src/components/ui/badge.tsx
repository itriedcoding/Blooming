import * as React from "react";
import { cva, type VariantProps } from "class-variance-authority";
import { cn } from "@/lib/utils";

const badgeVariants = cva(
  "inline-flex items-center gap-1.5 rounded border px-1.5 py-0.5 text-[10px] font-medium uppercase tracking-[0.07em]",
  {
    variants: {
      variant: {
        default: "border-neutral-800 bg-neutral-900/60 text-neutral-300",
        outline: "border-neutral-800 bg-transparent text-neutral-400",
        success: "border-emerald-900/70 bg-emerald-950/30 text-emerald-400",
        warning: "border-amber-900/70 bg-amber-950/30 text-amber-400",
        danger: "border-red-900/70 bg-red-950/30 text-red-400",
        info: "border-sky-900/70 bg-sky-950/30 text-sky-400",
        muted: "border-neutral-900 bg-neutral-950 text-neutral-500",
      },
    },
    defaultVariants: { variant: "default" },
  },
);

export interface BadgeProps
  extends React.HTMLAttributes<HTMLDivElement>,
    VariantProps<typeof badgeVariants> {}

function Badge({ className, variant, ...props }: BadgeProps) {
  return <div className={cn(badgeVariants({ variant }), className)} {...props} />;
}

export { Badge, badgeVariants };
