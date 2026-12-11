import { cva, type VariantProps } from "class-variance-authority";

export const checkboxVariants = cva(
  "group size-4 shrink-0 cursor-pointer appearance-none rounded-[4px] border border-input bg-background p-0 shadow-xs transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 disabled:cursor-not-allowed disabled:opacity-50 data-[checked]:border-primary data-[checked]:bg-primary data-[indeterminate]:border-primary data-[indeterminate]:bg-primary"
);

export const checkboxGroupVariants = cva("flex flex-col gap-2");

export type CheckboxVariants = VariantProps<typeof checkboxVariants>;
export type CheckboxGroupVariants = VariantProps<typeof checkboxGroupVariants>;
