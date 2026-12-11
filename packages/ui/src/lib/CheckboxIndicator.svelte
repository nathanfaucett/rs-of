<script lang="ts" module>
  export interface CheckboxIndicatorProps {
    class?: string;
  }
</script>

<script lang="ts">
  import { cn } from "./util/cn";

  let { class: className, ...rest }: CheckboxIndicatorProps = $props();
</script>

<span
  class={cn("flex items-center justify-center text-primary-foreground", className)}
  {...rest}
  aria-hidden="true"
>
  <svg
    class="hidden size-3 group-data-[checked]:block"
    aria-hidden="true"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="3"
    stroke-linecap="round"
    stroke-linejoin="round"
  >
    <path d="M20 6 9 17l-5-5" />
  </svg>
  <svg
    class="hidden size-3 group-data-[indeterminate]:block"
    aria-hidden="true"
    viewBox="0 0 24 24"
    fill="none"
    stroke="currentColor"
    stroke-width="3"
    stroke-linecap="round"
  >
    <path d="M5 12h14" />
  </svg>
</span>
