//! The tools DevPilot offers.

#[derive(Debug)]
pub struct Tool {
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub website: &'static str,
    /// The winget package to install, and a pattern for the ids that count as installed, so other
    /// editions are recognised too.
    pub windows: Option<(&'static str, &'static str)>,
    pub linux: Option<LinuxPackage>,
    /// A hint for distributions, or why it is not offered there.
    pub linux_note: Option<&'static str>,
}

#[derive(Debug)]
pub struct LinuxPackage {
    pub command: &'static str,
    pub version_arg: &'static str,
    /// Package names for apt-get, dnf, pacman and zypper; none when it is not packaged there.
    pub packages: PerManager,
    /// Extras that not every release has.
    pub optional: PerManager,
    /// Shell commands after installing; $1 is the user the distribution logs in as.
    pub post_install: &'static str,
}

type PerManager = [Option<&'static str>; 4];

/// The position of a package manager in the lists above.
pub fn manager_index(manager: &str) -> Option<usize> {
    ["apt-get", "dnf", "pacman", "zypper"].iter().position(|name| *name == manager)
}

const fn linux(command: &'static str, version_arg: &'static str, packages: PerManager) -> Option<LinuxPackage> {
    Some(LinuxPackage { command, version_arg, packages, optional: [None; 4], post_install: "" })
}

const fn tool(id: &'static str, name: &'static str, website: &'static str, description: &'static str) -> Tool {
    Tool { id, name, description, website, windows: None, linux: None, linux_note: None }
}

/// In the order the page lists them.
pub static TOOLS: [Tool; 13] = [
    Tool {
        windows: Some(("Git.Git", r"^Git\.Git$")),
        linux: linux("git", "--version", [Some("git"); 4]),
        ..tool("git", "Git", "https://git-scm.com", "Version control.")
    },
    Tool {
        windows: Some(("GitHub.cli", r"^GitHub\.cli$")),
        linux: linux("gh", "--version", [Some("gh"), Some("gh"), Some("github-cli"), Some("gh")]),
        ..tool(
            "gh",
            "GitHub CLI",
            "https://cli.github.com",
            "GitHub from the terminal: pull requests, issues, releases.",
        )
    },
    Tool {
        windows: Some(("Docker.DockerDesktop", r"^Docker\.DockerDesktop$")),
        linux: Some(LinuxPackage {
            command: "docker",
            version_arg: "--version",
            packages: [Some("docker.io"), Some("moby-engine"), Some("docker"), Some("docker")],
            optional: [
                Some("docker-compose-v2"),
                Some("docker-compose"),
                Some("docker-compose"),
                Some("docker-compose"),
            ],
            // Lets the user run docker without sudo, and starts the service.
            post_install: "usermod -aG docker \"$1\" 2>/dev/null || true\n\
                           if [ -d /run/systemd/system ]; then systemctl enable --now docker; fi\n",
        }),
        linux_note: Some(
            "Installs Docker Engine in this distribution. If you use Docker Desktop, turn on its WSL integration instead.",
        ),
        ..tool(
            "docker",
            "Docker",
            "https://www.docker.com",
            "Containers. Docker Desktop on Windows, Docker Engine inside a distribution.",
        )
    },
    Tool {
        windows: Some(("OpenJS.NodeJS.LTS", r"^OpenJS\.NodeJS(\.LTS)?$")),
        linux: linux(
            "node",
            "--version",
            [Some("nodejs npm"), Some("nodejs npm"), Some("nodejs npm"), Some("nodejs-default npm-default")],
        ),
        ..tool("node", "Node.js", "https://nodejs.org", "JavaScript runtime, with npm.")
    },
    Tool {
        windows: Some(("Python.Python.3.13", r"^Python\.Python\.3\.\d+$")),
        linux: linux(
            "python3",
            "--version",
            [
                Some("python3 python3-pip python3-venv"),
                Some("python3 python3-pip"),
                Some("python python-pip"),
                Some("python3 python3-pip"),
            ],
        ),
        ..tool("python", "Python", "https://www.python.org", "Python 3, with pip.")
    },
    Tool {
        windows: Some(("Microsoft.DotNet.SDK.10", r"^Microsoft\.DotNet\.SDK\.\d+$")),
        linux: linux(
            "dotnet",
            "--version",
            [Some("dotnet-sdk-10.0"), Some("dotnet-sdk-10.0"), Some("dotnet-sdk"), None],
        ),
        ..tool("dotnet", ".NET SDK", "https://dotnet.microsoft.com", "Build .NET apps (C#, F#).")
    },
    Tool {
        windows: Some(("GoLang.Go", r"^GoLang\.Go$")),
        linux: linux("go", "version", [Some("golang-go"), Some("golang"), Some("go"), Some("go")]),
        ..tool("go", "Go", "https://go.dev", "The Go programming language.")
    },
    Tool {
        windows: Some(("Rustlang.Rustup", r"^Rustlang\.Rust(up|\..+)$")),
        linux: linux("rustc", "--version", [Some("rustc cargo"), Some("rust cargo"), Some("rust"), Some("rust cargo")]),
        ..tool("rust", "Rust", "https://www.rust-lang.org", "Rust compiler and Cargo.")
    },
    Tool {
        windows: Some(("Microsoft.OpenJDK.21", r"^(Microsoft\.OpenJDK|EclipseAdoptium\.Temurin)\.\d+(\.JDK)?$")),
        linux: linux(
            "java",
            "-version",
            [
                Some("openjdk-21-jdk"),
                Some("java-21-openjdk-devel"),
                Some("jdk21-openjdk"),
                Some("java-21-openjdk-devel"),
            ],
        ),
        ..tool("java", "Java (OpenJDK 21)", "https://openjdk.org", "Java Development Kit.")
    },
    Tool {
        linux: linux(
            "gcc",
            "--version",
            [Some("build-essential"), Some("gcc gcc-c++ make"), Some("base-devel"), Some("gcc gcc-c++ make")],
        ),
        ..tool("build", "Build tools", "https://gcc.gnu.org", "C/C++ compiler (gcc), make and related tools.")
    },
    Tool {
        windows: Some(("Microsoft.VisualStudioCode", r"^Microsoft\.VisualStudioCode$")),
        linux_note: Some("Install VS Code on Windows; it connects to WSL distributions by itself."),
        ..tool(
            "vscode",
            "Visual Studio Code",
            "https://code.visualstudio.com",
            "Code editor. Opens WSL folders with its WSL extension.",
        )
    },
    Tool {
        windows: Some(("Microsoft.WindowsTerminal", r"^Microsoft\.WindowsTerminal(\.Preview)?$")),
        linux_note: Some("A Windows app; it opens WSL distributions as tabs."),
        ..tool(
            "terminal",
            "Windows Terminal",
            "https://aka.ms/terminal",
            "Tabs for PowerShell, Command Prompt and every WSL distribution.",
        )
    },
    Tool {
        windows: Some(("Microsoft.PowerShell", r"^Microsoft\.PowerShell(\.Preview)?$")),
        linux_note: Some("Offered for Windows only."),
        ..tool("pwsh", "PowerShell 7", "https://aka.ms/powershell", "The current, cross-platform PowerShell.")
    },
];
