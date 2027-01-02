use std::{env, fs};

use futures::executor::block_on;
use uuid::Uuid;

use file_system::{FileSystem, Residency};

fn main() {
    block_on(async {
        let root = env::temp_dir().join(format!("file-system-{}", Uuid::now_v7()));
        let file_system = FileSystem::open(&root, 1_u8)
            .await
            .expect("open local file system");
        file_system
            .set_residency("", Residency::Full)
            .await
            .expect("retain local file content");
        file_system
            .client()
            .create_dir("notes")
            .await
            .expect("create notes directory");
        file_system
            .client()
            .create_file("notes/hello.txt")
            .await
            .expect("create hello file");
        file_system
            .client()
            .write("notes/hello.txt", b"hello")
            .await
            .expect("write hello file");
        assert_eq!(
            file_system
                .client()
                .read("notes/hello.txt")
                .await
                .expect("read hello file"),
            b"hello",
        );

        drop(file_system);
        fs::remove_dir_all(root).expect("remove temporary file system");
    });
}
