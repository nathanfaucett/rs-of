# Management glossary

**Management Service**:
The authority for roles, permissions, and assignments. It authorizes administration in other contexts but does not own their records, including Device records.

**Management Application**:
The operator application for Installation administration. Its OAuth Clients authenticate through the IdP. Its Roles grant explicit administrative permissions to Users.

**Permission**:
A named action with Application or Installation scope.

**Role**:
A group of explicit permissions whose assignments grant authority to a User.

**Application-scoped Permission**:
Authority for a named action within one Application. It grants no Installation-wide authority.

**Installation-scoped Permission**:
Authority for a named action across an Installation, including authorized infrastructure administration.
