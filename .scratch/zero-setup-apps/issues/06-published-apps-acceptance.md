# 06. Check the published apps end to end

Status: ready-for-human

Work status: blocked

Blocked by: [03](03-connect-across-networks.md), [04](04-use-default-signaling-server.md), and [05](05-sdk-owned-device-sync.md)

Spec: [Apps that sync without a server to run](../spec.md)

## Outcome

A person with two devices and the GitHub Pages site can use and sync both apps without setting anything up.

## Acceptance

Use clean profiles on a computer and a phone, on different networks. Record browsers, networks, and results.

- [ ] Open both published apps, then reopen them offline.
- [ ] Pair Password Manager. Edit a vault on each device while offline, reconnect, and check that both edits appear.
- [ ] Pair Logger on the same devices. Sync an Entry and a photo in both directions.
- [ ] Check that Password Manager still syncs after pairing Logger, and that leaving sync in one app does not affect the other.
- [ ] At no point run a server, enter a server URL, or create an account.
- [ ] Update the README support table with only what passed.

This does not qualify other browsers, native apps, or every network.
