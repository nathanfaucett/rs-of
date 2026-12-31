use tokio::signal::ctrl_c;
#[cfg(unix)]
use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

pub async fn shutdown_signal(cancellation_token: CancellationToken) {
    let ctrl_c = async { ctrl_c().await };

    #[cfg(unix)]
    let terminate = async {
        match signal(SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
                Ok(())
            }
            Err(e) => Err(e),
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    let result = tokio::select! {
      result = ctrl_c => result,
      result = terminate => result,
    };

    match result {
        Ok(()) => log::info!("shutdown signal received, shutting down"),
        Err(e) => log::error!("error receiving shutdown signal: {e}"),
    }

    cancellation_token.cancel();
}

#[cfg(all(test, unix))]
mod tests {
    use std::{
        process::{Command, id},
        time::Duration,
    };

    use tokio::{pin, select, time::timeout};
    use tokio_util::sync::CancellationToken;

    use super::shutdown_signal;

    #[tokio::test]
    async fn terminate_signal_cancels_the_token() {
        let token = CancellationToken::new();
        let shutdown = shutdown_signal(token.clone());
        pin!(shutdown);

        // The first poll installs the handlers, so the signal cannot end the test process.
        select! {
            biased;
            () = &mut shutdown => panic!("shut down without a signal"),
            () = async {} => {}
        }
        assert!(!token.is_cancelled());

        let sent = Command::new("kill")
            .args(["-TERM", &id().to_string()])
            .status()
            .expect("send the terminate signal");
        assert!(sent.success());

        timeout(Duration::from_secs(10), shutdown)
            .await
            .expect("the terminate signal ends the wait");
        assert!(token.is_cancelled());
    }
}
