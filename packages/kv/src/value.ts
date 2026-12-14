/** Any JSON-serializable value the database can store or return. */
export type KvValue = string | number | boolean | null | KvValue[] | { [key: string]: KvValue };
