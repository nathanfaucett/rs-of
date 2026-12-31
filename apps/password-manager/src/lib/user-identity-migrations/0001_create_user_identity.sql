CREATE TABLE user_identity (
  subject TEXT PRIMARY KEY,
  salt TEXT NOT NULL,
  algorithm TEXT NOT NULL,
  iterations INTEGER NOT NULL,
  public_key TEXT NOT NULL,
  ciphertext TEXT NOT NULL,
  nonce TEXT NOT NULL,
  created_at TEXT NOT NULL
);
