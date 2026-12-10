import { redirect } from "@sveltejs/kit";
import { resolve } from "$app/paths";
import type { PageLoad } from "./$types";

export const load: PageLoad = async (event) => {
  await event.parent();
  redirect(302, resolve("/"));
};
