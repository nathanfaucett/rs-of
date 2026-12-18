import { expect, test } from "vitest";
import { detectLoginForms } from "./login-form";

test.each([
  ['<form><input id="user"><input id="pass" type="password"></form>', [["user", "pass"]]],
  ['<form><input id="pass" type="password"></form>', [[null, "pass"]]],
  [
    '<form><input id="a" type="password"></form><form><input id="b" type="password"></form>',
    [
      [null, "a"],
      [null, "b"],
    ],
  ],
  [
    '<form><input id="u" autocomplete="section-login username"><input id="other"><input id="p" type="password" autocomplete="current-password"></form>',
    [["u", "p"]],
  ],
  ['<input type="password"><form><input type="password" autocomplete="new-password"></form>', []],
])("detects login fields in %s", (markup, expected) => {
  const doc = new DOMParser().parseFromString(markup, "text/html");
  expect(
    detectLoginForms(doc).map(({ username, password }) => [username?.id ?? null, password.id])
  ).toEqual(expected);
});
