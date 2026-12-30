import { tick } from "svelte";

export async function focusFirstInvalid(form: HTMLFormElement) {
  await tick();
  form
    .querySelector<HTMLElement>('[aria-invalid="true"]:not(:disabled), [data-invalid-group]')
    ?.focus();
}
