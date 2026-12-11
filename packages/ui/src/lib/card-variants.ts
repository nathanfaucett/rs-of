import { cva, type VariantProps } from "class-variance-authority";

export const cardVariants = cva("rounded-xl border bg-card text-card-foreground shadow-sm", {
  variants: {
    tone: {
      default: "",
      subtle: "bg-muted shadow-none",
      danger: "border-destructive/50",
    },
  },
  defaultVariants: { tone: "default" },
});

export const cardHeaderVariants = cva("flex flex-wrap items-start justify-between gap-4 px-6 pt-6");

export const cardHeadingVariants = cva("flex min-w-0 flex-col gap-1.5");

export const cardTitleVariants = cva("font-semibold leading-none");

export const cardDescriptionVariants = cva("text-sm text-muted-foreground");

export const cardActionsVariants = cva("flex flex-wrap items-center gap-2");

export const cardBodyVariants = cva("p-6");

export type CardVariants = VariantProps<typeof cardVariants>;
export type CardHeaderVariants = VariantProps<typeof cardHeaderVariants>;
export type CardHeadingVariants = VariantProps<typeof cardHeadingVariants>;
export type CardTitleVariants = VariantProps<typeof cardTitleVariants>;
export type CardDescriptionVariants = VariantProps<typeof cardDescriptionVariants>;
export type CardActionsVariants = VariantProps<typeof cardActionsVariants>;
export type CardBodyVariants = VariantProps<typeof cardBodyVariants>;
