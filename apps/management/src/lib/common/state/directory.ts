import { idpAdministration } from "./idpAdministration";
import { idpApi } from "./idpClient.svelte";

const PAGE = 100;

async function readAll<T>(read: (page: { offset: number; limit: number }) => Promise<T[]>) {
  const rows: T[] = [];
  for (;;) {
    const page = await read({ offset: rows.length, limit: PAGE });
    rows.push(...page);
    if (page.length < PAGE) return rows;
  }
}

export function readAllUsers() {
  return readAll((page) => idpApi.listUsers(page));
}

export function readAllApplications() {
  return readAll((page) => idpAdministration.listApplications(page));
}
