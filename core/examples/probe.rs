//! Probe: why does the InnerTube session fail on this machine?

#[tokio::main]
async fn main() {
    match innertube_rs::Innertube::new().await {
        Ok(_) => println!("session ok"),
        Err(error) => {
            println!("error: {error}");
            println!("debug: {error:?}");

            let mut source = std::error::Error::source(&error);
            while let Some(cause) = source {
                println!("cause: {cause}");
                println!("  debug: {cause:?}");
                source = cause.source();
            }
        }
    }
}
