import type { FileSystemHandle } from "../pkg/file_system_wasm.js";
import { asFileSystemError, failure } from "./error.js";
import { Handle } from "./handle.js";
import type { FileOperations } from "./operations.js";

const MAX_TIMER_MS = 2 ** 31 - 1;

/** The open root that a File System and its clients share. A remote root has no control. */
export class Root {
  readonly #open: Handle<{ operations: FileOperations; control: FileSystemHandle | undefined }>;

  constructor(operations: FileOperations, control?: FileSystemHandle) {
    this.#open = new Handle(
      { operations, control },
      () => {
        operations.close?.();
        control?.close();
        control?.free();
      },
      "filesystem is closed"
    );
  }

  check(): void {
    this.#open.get();
  }

  control(): FileSystemHandle {
    const { control } = this.#open.get();
    if (!control) {
      throw failure("unsupported", "a remote filesystem owns its Residency and synchronization");
    }
    return control;
  }

  /** Runs one admitted call. The deadline limits only the wait for a remote root. */
  async run<T>(
    operation: (operations: FileOperations) => Promise<T>,
    deadline?: number
  ): Promise<T> {
    try {
      const remote = !this.#open.get().control;
      const result = this.#open.run(({ operations }) => operation(operations));
      return await (remote && deadline !== undefined ? expire(result, deadline) : result);
    } catch (error) {
      throw asFileSystemError(error);
    }
  }

  close(): void {
    this.#open.close();
  }
}

async function expire<T>(result: Promise<T>, deadline: number): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined;
  try {
    return await Promise.race([
      result,
      new Promise<never>((_resolve, reject) => {
        timer = setTimeout(
          () => reject(failure("timeout", "filesystem deadline expired")),
          Math.min(deadline, MAX_TIMER_MS)
        );
      }),
    ]);
  } finally {
    clearTimeout(timer);
  }
}
