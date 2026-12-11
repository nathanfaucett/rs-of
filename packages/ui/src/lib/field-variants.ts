import { cva, type VariantProps } from "class-variance-authority";

export const fieldVariants = cva("flex flex-col gap-2");

export const fieldLabelVariants = cva("text-sm font-medium leading-none");

export const fieldLabelTextVariants = cva("inline-flex items-baseline gap-1");

export const fieldRequiredVariants = cva("text-destructive before:content-['*']");

export const fieldDescriptionVariants = cva("text-sm text-muted-foreground");

export const fieldIssuesVariants = cva("text-sm text-destructive");

export type FieldVariants = VariantProps<typeof fieldVariants>;
export type FieldLabelVariants = VariantProps<typeof fieldLabelVariants>;
export type FieldLabelTextVariants = VariantProps<typeof fieldLabelTextVariants>;
export type FieldRequiredVariants = VariantProps<typeof fieldRequiredVariants>;
export type FieldDescriptionVariants = VariantProps<typeof fieldDescriptionVariants>;
export type FieldIssuesVariants = VariantProps<typeof fieldIssuesVariants>;
