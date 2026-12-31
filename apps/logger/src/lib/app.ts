import { createOfflineApp } from "@ofsdk/sdk";

export const app = createOfflineApp({ id: "logger" });

/** SQL Database of the default workspace, and the Storage creation key for all Logger records. */
export const recordsName = app.name("records");
/** File System of the default workspace, and the Storage creation key for all Logger images. */
export const imagesName = app.name("images");
