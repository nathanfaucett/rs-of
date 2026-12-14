export type {
  SqlPublication,
  SqlReplicaIntent,
  SqlReplicaPeer,
  SqlReplicaSession,
} from "../pkg/ofdb_sql_wasm.js";
export { Client } from "./client.js";
export { Database, type HistoryRecord } from "./database.js";
export type { DirectReplicaConnection, DirectReplicaOptions } from "./direct-replica.js";
export type { DbErrorKind } from "./error.js";
export { CommitError, DbError, SqlError } from "./error.js";
export type {
  Migration,
  MigrationPhase,
  MigrationQueryKind,
  MigrationResult,
} from "./migration.js";
export { MigrationError } from "./migration.js";
export type { QueryParams, Result } from "./result.js";
export type { ExecuteErrorReason, Row, RowParser } from "./select.js";
export { ExecuteError } from "./select.js";
export { Transaction } from "./transaction.js";
export type { JsonValue, SqlValue, ValueType } from "./value.js";

// Sync exports - import to ensure they're included in bundle
import { JsSqlSyncTransport, SqlHistoryResult, SqlHistoryRole } from "./database.js";

export { JsSqlSyncTransport, SqlHistoryResult, SqlHistoryRole };
