import { cva, type VariantProps } from "class-variance-authority";

export const dialogBackdropVariants = cva("fixed inset-0 z-50 bg-black/80");

export const dialogContentVariants = cva(
  "fixed left-1/2 top-1/2 z-50 flex max-h-[90dvh] w-full max-w-lg overflow-hidden -translate-x-1/2 -translate-y-1/2 flex-col gap-4 rounded-lg border bg-background p-6 text-foreground shadow-lg"
);

export const dialogHeaderVariants = cva("flex shrink-0 items-start justify-between gap-4");

export const dialogTitleVariants = cva("text-lg font-semibold leading-none tracking-tight");

export const dialogDescriptionVariants = cva("text-sm text-muted-foreground");

export const dialogCloseVariants = cva(
  "inline-flex size-8 shrink-0 items-center justify-center rounded-md text-muted-foreground motion-safe:transition-colors hover:bg-accent hover:text-accent-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2"
);

export const dialogBodyVariants = cva(
  "flex min-h-0 flex-1 flex-col gap-4 overflow-auto overscroll-contain pb-1"
);

export type DialogBackdropVariants = VariantProps<typeof dialogBackdropVariants>;
export type DialogContentVariants = VariantProps<typeof dialogContentVariants>;
export type DialogHeaderVariants = VariantProps<typeof dialogHeaderVariants>;
export type DialogTitleVariants = VariantProps<typeof dialogTitleVariants>;
export type DialogDescriptionVariants = VariantProps<typeof dialogDescriptionVariants>;
export type DialogCloseVariants = VariantProps<typeof dialogCloseVariants>;
export type DialogBodyVariants = VariantProps<typeof dialogBodyVariants>;
