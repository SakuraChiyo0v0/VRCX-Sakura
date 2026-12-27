use vrcx_0_runtime_host_desktop::dataset_sync::nas_photos::index_existing;
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    assert!(
        args.len() == 4 && (args[3] == "preview" || args[3] == "apply"),
        "usage: nas_photo_index <profile-dir> <UNC root> <workspace> preview|apply"
    );
    vrcx_0_persistence::secrets::init_secrets(
        vrcx_0_platform::machine_key::derive_secrets_key(),
        false,
    );
    match index_existing(
        std::path::Path::new(&args[0]),
        args[1].to_str().unwrap(),
        args[2].to_str().unwrap(),
        args[3] == "apply",
    )
    .await
    {
        Ok(report) => println!("{report:?}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1)
        }
    }
}
