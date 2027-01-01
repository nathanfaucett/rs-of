# Device glossary

The shared [glossary](../../GLOSSARY.md) defines Device, Device Group, Node and Sync Rule.

**Node Group**:
The Device Group of an Installation. Its members are Nodes.

**Device Service**:
The API to the Node Group. It checks permissions and changes the group on the Services Node. It keeps no Device data of its own.

**Services Node**:
The Node that the services use. It cannot be removed or limited by a Sync Rule.

**Device ID**:
The identifier of a member of the Node Group. It is distinct from the public key and from any User subject.

**Invitation**:
A one-time offer for one new Node to join the group. It expires, and it grants nothing until a person confirms the new Node.

**Confirmation**:
The decision to add the Node that used an Invitation, after a person compared its public key on both devices.

**Removal**:
The end of a Node's membership. Other Nodes stop exchanges with it when they learn of the Removal. Removal does not erase the data that the Node already has.

**Resource Selection**:
The current per-Resource replication setting. Storage keeps it until Sync Rules replace it.
