# 10. Connect devices across networks

Status: ready-for-agent

Blocked by: [08](08-native-direct-sync.md)

Milestone: [Additional resource and client support](../../../docs/goal.md#m4--additional-resource-and-client-support)

Spec: [Password Manager on web, extension, desktop, Android, and iOS](../spec.md)

## What to build

Let a phone on a mobile network sync with a computer at home.

## Acceptance checks

- [ ] Web, extension, and native clients accept a list of STUN and TURN servers in settings. A pairing invitation can carry the list.
- [ ] The default list is empty unless a build or Node supplies one. The UI explains that a missing relay limits sync to one network.
- [ ] A Unified Node can publish its STUN and TURN settings with short-lived credentials. The Node documentation shows a tested TURN setup.
- [ ] A test with two isolated networks connects through TURN and converges. A second test connects through STUN where the NAT permits it.
- [ ] The relay sees only encrypted traffic. The document lists the metadata that the relay and signaling server can see.
- [ ] A device that changes network reconnects without User action.
- [ ] Status separates these causes: signaling unreachable, peer offline, and no network path.
- [ ] With no relay and no peer online, local use is not affected and the UI does not show an error.

## Scope and non-goals

Owns ICE configuration in the SDK and native crate, and discovery from the Node. Use an existing TURN server. Do not write one.

## Current evidence

`packages/sdk/src/peer-transport.ts` calls `new RTCPeerConnection()` with no configuration.
