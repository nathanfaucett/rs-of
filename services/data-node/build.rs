use std::io;

fn main() -> io::Result<()> {
    tonic_prost_build::compile_protos("proto/resources.proto")
}
