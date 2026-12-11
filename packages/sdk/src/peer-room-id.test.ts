import { expect, it } from "vitest";
import { createRoomPhrase, deriveRoomId } from "./peer-room-id.js";

it("derives the v1 Room ID from the original BIP-39 entropy", async () => {
  await expect(deriveRoomId(`${" ABANDON ".repeat(11)} ABOUT\n`)).resolves.toBe(
    "b0978083b86f2337381227e1e3169a5455c2b865c49c27b802e780a013539037"
  );
  await expect(
    deriveRoomId("legal winner thank year wave sausage worth useful legal winner thank yellow")
  ).resolves.toBe("4bf0569dd7a2c8764df73525224b5f319e1845af7d0ffe8dfee5ff91213d3c0c");
  await expect(deriveRoomId("abandon ".repeat(12))).rejects.toThrow("Invalid Room phrase");
});

it("generates a valid twelve-word Room phrase", async () => {
  const phrase = createRoomPhrase();
  expect(phrase.split(" ")).toHaveLength(12);
  await expect(deriveRoomId(phrase)).resolves.toMatch(/^[0-9a-f]{64}$/);
});
