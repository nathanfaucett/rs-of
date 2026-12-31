CREATE TABLE vaults (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL,
  created_at TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'ready'
);
CREATE TABLE protected_vault_keys (
  id TEXT PRIMARY KEY,
  vault_id TEXT NOT NULL,
  ciphertext TEXT NOT NULL
);
CREATE INDEX idx_protected_vault_keys_vault ON protected_vault_keys(vault_id);
CREATE TABLE secrets (
  id TEXT PRIMARY KEY,
  vault_id TEXT NOT NULL,
  ciphertext TEXT NOT NULL,
  nonce TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX idx_secrets_vault ON secrets(vault_id);
CREATE TABLE folders (
  id TEXT PRIMARY KEY,
  vault_id TEXT NOT NULL,
  ciphertext TEXT NOT NULL,
  nonce TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX idx_folders_vault ON folders(vault_id);
