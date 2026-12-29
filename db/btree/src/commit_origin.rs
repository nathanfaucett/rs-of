#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CommitOrigin {
    #[default]
    LocalClient,
    RemoteSync,
    LocalMetadata,
}
