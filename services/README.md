# Services

See the [standalone data Node](data-node/README.md) for service-free replication between provisioned full members.
Start with [local Unified setup](../README.md#local-backend) to run one Node. See [container deployment](../docs/deployment.md) for the separate service composition.

| Context                       | Service guide                              | HTTP host                                        |
| ----------------------------- | ------------------------------------------ | ------------------------------------------------ |
| Identity and OAuth            | [IdP](idp-service/README.md)               | [IdP server](idp-server/README.md)               |
| Administrative policy         | [Management](management-service/README.md) | [Management server](management-server/README.md) |
| Device lifecycle              | [Device](device-service/README.md)         | [Device server](device-server/README.md)         |
| Resource access and Selection | [Storage](storage-service/README.md)       | [Storage server](storage-server/README.md)       |
| Room presence                 | [Signaling](signaling-service/README.md)   | [Signaling server](signaling-server/README.md)   |

Use the [generated HTTP contracts](../openapi/) and the [system tests](../tests/system/README.md) for current behavior. See [target architecture](../docs/architecture.md#context-ownership) for ownership boundaries.
