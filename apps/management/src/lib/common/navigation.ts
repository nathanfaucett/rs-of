import AppWindow from "@lucide/svelte/icons/app-window";
import Database from "@lucide/svelte/icons/database";
import Laptop from "@lucide/svelte/icons/laptop";
import LayoutDashboard from "@lucide/svelte/icons/layout-dashboard";
import Users from "@lucide/svelte/icons/users";

import type { Component } from "svelte";

type NavigationLink<Path extends string> = {
  label: string;
  path: Path;
  icon: Component<{
    class?: string;
    size?: number;
    "aria-hidden"?: "true" | boolean;
  }>;
  mobileLabel?: string;
};

export const dashboard: NavigationLink<"/"> = {
  label: "Dashboard",
  path: "/",
  icon: LayoutDashboard,
};

export const managementSections: (NavigationLink<
  "/applications" | "/devices" | "/storage" | "/users"
> & {
  description: string;
})[] = [
  {
    label: "Applications",
    mobileLabel: "Apps",
    path: "/applications",
    icon: AppWindow,
    description: "Manage applications, OAuth clients, and application access.",
  },
  {
    label: "Devices",
    path: "/devices",
    icon: Laptop,
    description: "Pair, approve, or revoke Devices.",
  },
  {
    label: "Storage",
    path: "/storage",
    icon: Database,
    description: "Browse Resources and choose where to keep copies.",
  },
  {
    label: "Users",
    path: "/users",
    icon: Users,
    description: "Manage user records, account security, and role assignments.",
  },
];
