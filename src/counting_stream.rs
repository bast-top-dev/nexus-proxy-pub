use std::{
    io::Result,
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    task::{Context, Poll},
};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub struct CountingStream<T> {
    inner: T,
    bytes_written: Arc<AtomicUsize>,
}

impl<T> AsyncRead for CountingStream<T>
where
    T: AsyncRead + Unpin,
{
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<Result<()>> {
        let before_len = buf.filled().len();
        let pin = Pin::new(&mut self.inner);
        match pin.poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                let read_now = buf.filled().len() - before_len;
                self.bytes_written.fetch_add(read_now, Ordering::Relaxed);
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl<T> AsyncWrite for CountingStream<T>
where
    T: AsyncWrite + Unpin,
{
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<Result<usize>> {
        let pin = Pin::new(&mut self.inner);
        match pin.poll_write(cx, buf) {
            Poll::Ready(Ok(n)) => {
                self.bytes_written.fetch_add(n, Ordering::Relaxed);
                Poll::Ready(Ok(n))
            }
            other => other,
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

pub fn new<T>(inner: T) -> (CountingStream<T>, Arc<AtomicUsize>)
where
    T: AsyncRead + AsyncWrite + Unpin,
{
    let bytes_written = Arc::new(AtomicUsize::new(0));
    (
        CountingStream {
            inner,
            bytes_written: bytes_written.clone(),
        },
        bytes_written,
    )
}

#[cfg(test)]
mod tests {

    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn test_counting_stream() {
        // Create a duplex stream for testing
        let (client, mut server) = tokio::io::duplex(64);
        // Wrap the client in a CountingStream
        let (mut client, bytes_written) = new(client);

        // Define some messages to send
        let message_1 = b"Hello";
        let message_2 = b"World";

        let mut buf = vec![0; 5];

        // Write messages from client to server and read them back
        client.write_all(message_1).await.unwrap();
        server.read(&mut buf).await.unwrap();
        assert_eq!(&buf, message_1);
        assert_eq!(bytes_written.load(Ordering::Relaxed), message_1.len()); // Ensure the bytes_written counter is correct

        // Write the second message
        server.write_all(message_2).await.unwrap();
        client.read(&mut buf).await.unwrap();
        assert_eq!(&buf, message_2);
        assert_eq!(
            bytes_written.load(Ordering::Relaxed),
            message_2.len() + message_1.len()
        ); // Ensure the bytes_written counter is correct
    }
}
