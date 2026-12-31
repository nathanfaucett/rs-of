import { FileSystem } from "@ofsdk/file-system";
import * as sdk from "@ofsdk/sdk";
import { Database } from "@ofsdk/sql";

const modules = { ...sdk, Database, FileSystem };

declare global {
  interface Window {
    of: typeof modules;
  }
}

window.of = modules;
