use async_trait::async_trait;
use std::path::PathBuf;
use std::process::Stdio;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, BufReader};
use tokio::process::{Child, Command};

/// One live pipe pair to an MCP server.
pub struct Connection {
    /// Server stdout (one JSON-RPC message per line).
    pub reader: Box<dyn AsyncBufRead + Send + Unpin>,
    /// Server stdin.
    pub writer: Box<dyn AsyncWrite + Send + Unpin>,
    /// Dropped when the connection is discarded; the process connector keeps
    /// the child here so dropping kills it.
    pub guard: Option<Box<dyn Send + Sync>>,
}

/// Creates connections. Called again after a crash to restart the server.
#[async_trait]
pub trait Connector: Send + Sync {
    /// Establish a fresh connection.
    async fn connect(&self) -> std::io::Result<Connection>;

    /// Short description for logs.
    fn describe(&self) -> String;
}

/// Spawns the executor as a child process with piped stdio.
#[derive(Debug, Clone)]
pub struct ProcessConnector {
    /// Executable path.
    pub path: PathBuf,
    /// Arguments.
    pub args: Vec<String>,
    /// Environment variables set for the child on top of the inherited ones.
    pub env: Vec<(String, String)>,
}

impl ProcessConnector {
    /// Connector for `path` with `args`.
    pub fn new(path: impl Into<PathBuf>, args: Vec<String>) -> Self {
        Self {
            path: path.into(),
            args,
            env: Vec::new(),
        }
    }

    /// Also set these variables in the child's environment.
    pub fn with_env(mut self, env: Vec<(String, String)>) -> Self {
        self.env = env;
        self
    }
}

#[allow(dead_code)]
struct ChildGuard(Child);

#[async_trait]
impl Connector for ProcessConnector {
    async fn connect(&self) -> std::io::Result<Connection> {
        let mut cmd = Command::new(&self.path);
        cmd.args(&self.args)
            .envs(self.env.iter().map(|(k, v)| (k, v)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            // CREATE_NO_WINDOW: never flash a console for the executor.
            cmd.creation_flags(0x0800_0000);
        }
        let mut child = cmd.spawn()?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| std::io::Error::other("no stdin"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| std::io::Error::other("no stdout"))?;
        if let Some(stderr) = child.stderr.take() {
            let name = self.path.display().to_string();
            tokio::spawn(async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    tracing::debug!(executor = %name, "stderr: {line}");
                }
            });
        }
        Ok(Connection {
            reader: Box::new(BufReader::new(stdout)),
            writer: Box::new(stdin),
            guard: Some(Box::new(ChildGuard(child))),
        })
    }

    fn describe(&self) -> String {
        format!("{} {}", self.path.display(), self.args.join(" "))
    }
}

/// Connector that builds connections from a closure. Used with in-memory
/// pipes in tests and for embedding a server in the same process.
pub struct FnConnector<F>(pub F);

#[async_trait]
impl<F> Connector for FnConnector<F>
where
    F: Fn() -> std::io::Result<Connection> + Send + Sync,
{
    async fn connect(&self) -> std::io::Result<Connection> {
        (self.0)()
    }

    fn describe(&self) -> String {
        "in-memory connector".into()
    }
}
