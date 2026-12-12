//! Runs the service until it is asked to stop.

use std::io;
use std::sync::Arc;

use tokio::net::TcpListener;

use crate::{ForecastTable, router};

/// Answers requests until Ctrl-C or SIGTERM, then finishes the open ones.
pub async fn serve(address: &str, table: ForecastTable) -> io::Result<()> {
    let listener = TcpListener::bind(address).await?;
    tracing::info!(
        address = %listener.local_addr()?,
        forecasts = table.len(),
        "serving"
    );
    axum::serve(listener, router(Arc::new(table)))
        .with_graceful_shutdown(stop_requested())
        .await
}

async fn stop_requested() {
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        // Docker stops a container with SIGTERM.
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = interrupt => {}
                _ = terminate.recv() => {}
            }
            return;
        }
    }
    if interrupt.await.is_err() {
        // Without a working signal handler, run until the process is killed.
        std::future::pending::<()>().await;
    }
}
