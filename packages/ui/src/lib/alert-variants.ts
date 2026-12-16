import { cva, type VariantProps } from "class-variance-authority";

export const alertVariants = cva(
  "relative flex w-full gap-2.5 rounded-lg border bg-card px-4 py-3 text-sm text-card-foreground",
  {
    variants: {
      tone: {
        info: "",
        success: "border-green-500/50 text-green-700 dark:border-green-500/40 dark:text-green-400",
        warning: "border-amber-500/50 text-amber-800 dark:text-amber-300",
        danger: "border-destructive/50 text-destructive",
      },
    },
    defaultVariants: { tone: "info" },
  }
);

export const alertIconVariants = cva("mt-0.5 size-4 shrink-0", {
  variants: {
    tone: {
      info: "text-foreground",
      success: "text-green-600 dark:text-green-400",
      warning: "text-amber-700 dark:text-amber-400",
      danger: "text-destructive",
    },
  },
});

export const alertContentVariants = cva("min-w-0 flex-1");

export const alertTitleVariants = cva("font-medium leading-none tracking-tight");

export const alertBodyVariants = cva("mt-1 text-sm text-current/90");

export type AlertVariants = VariantProps<typeof alertVariants>;
export type AlertIconVariants = VariantProps<typeof alertIconVariants>;
export type AlertContentVariants = VariantProps<typeof alertContentVariants>;
export type AlertTitleVariants = VariantProps<typeof alertTitleVariants>;
export type AlertBodyVariants = VariantProps<typeof alertBodyVariants>;
