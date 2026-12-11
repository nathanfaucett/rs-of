<script lang="ts" module>
	import type { LabelOptions } from "@ui-sdk/svelte/label";
	import type { HTMLLabelAttributes } from "svelte/elements";

	export interface LabelProps extends HTMLLabelAttributes, LabelOptions {}
</script>

<script lang="ts">
	import { Label as SDKLabel } from "@ui-sdk/svelte/label";
	import { fieldLabelVariants } from "./field-variants";
	import { cn } from "./util/cn";

	let { class: className, ...rest }: LabelProps = $props();
</script>

<SDKLabel class={cn(fieldLabelVariants(), className)} {...rest} />
