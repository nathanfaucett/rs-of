import type { Secret } from "./secret";
import type { SecretDraft } from "./secret-draft";

type Field = { label: string; protected?: boolean; rows?: number; required?: boolean };
type TypedKind = "card" | "identity" | "sshKey";
type Details<K extends TypedKind> = Extract<Secret, { kind: K }>;
const fields = {
  card: {
    cardholderName: { label: "Cardholder name" },
    brand: { label: "Brand" },
    number: { label: "Card number", protected: true },
    expMonth: { label: "Expiration month" },
    expYear: { label: "Expiration year" },
    code: { label: "Security code", protected: true },
  } satisfies Record<keyof Details<"card">["card"], Field>,
  identity: {
    title: { label: "Title" },
    firstName: { label: "First name" },
    middleName: { label: "Middle name" },
    lastName: { label: "Last name" },
    address1: { label: "Address line 1", protected: true },
    address2: { label: "Address line 2", protected: true },
    address3: { label: "Address line 3", protected: true },
    city: { label: "City" },
    state: { label: "State" },
    postalCode: { label: "Postal code" },
    country: { label: "Country" },
    company: { label: "Company" },
    email: { label: "Email", protected: true },
    phone: { label: "Phone", protected: true },
    ssn: { label: "Social Security number", protected: true },
    username: { label: "Username" },
    passportNumber: { label: "Passport number", protected: true },
    licenseNumber: { label: "License number", protected: true },
  } satisfies Record<keyof Details<"identity">["identity"], Field>,
  sshKey: {
    privateKey: { label: "Private key", protected: true, rows: 5, required: true },
    publicKey: { label: "Public key" },
    keyFingerprint: { label: "Key fingerprint" },
  } satisfies Record<keyof Details<"sshKey">["sshKey"], Field>,
};

export function typedFields(item: Secret | SecretDraft) {
  const kind = item.kind;
  switch (kind) {
    case "card":
    case "identity":
    case "sshKey": {
      const values: Record<string, string | null | undefined> =
        item.kind === "card" ? item.card : item.kind === "identity" ? item.identity : item.sshKey;
      return { values, fields: Object.entries<Field>(fields[kind]) };
    }
    default:
      return undefined;
  }
}
