// Installed-tool resolution and child environment confinement for the Action.
import {accessSync, constants, realpathSync, statSync} from "node:fs";
import {delimiter, isAbsolute, join, relative, resolve, sep} from "node:path";
import {spawnSync} from "node:child_process";

/**
 * Credentials a JavaScript action's environment can carry: the `token` input (the runner exposes
 * inputs as `INPUT_*`), the variables `gh` authenticates with, and the runner's own service tokens.
 * The analyzer needs none of them.
 */
const ANALYZER_DENIED_VARIABLES = [
  "INPUT_TOKEN",
  "GH_TOKEN",
  "GITHUB_TOKEN",
  "GH_ENTERPRISE_TOKEN",
  "GITHUB_ENTERPRISE_TOKEN",
  "ACTIONS_RUNTIME_TOKEN",
  "ACTIONS_ID_TOKEN_REQUEST_TOKEN",
];

/**
 * Returns a copy of `env` without the named variables. Names are matched case-insensitively because
 * Windows environment names are, and a copied `process.env` keeps whatever casing the variable was
 * set with (`Gh_Token` is still `GH_TOKEN` to a child).
 */
export function withoutVariables(env, names) {
  const denied = new Set(names.map((name) => name.toUpperCase()));
  return Object.fromEntries(Object.entries(env).filter(([name]) => !denied.has(name.toUpperCase())));
}

/** Returns the analyzer's environment: the given one without any credential variable. */
export function analyzerEnvironment(env) {
  return withoutVariables(env, ANALYZER_DENIED_VARIABLES);
}

const TOOL_ENVIRONMENT = new Set([
  "PATH", "SYSTEMROOT", "SYSTEMDRIVE", "WINDIR", "COMSPEC", "TEMP", "TMP", "TMPDIR",
  "HOME", "USERPROFILE", "HOMEDRIVE", "HOMEPATH", "APPDATA", "LOCALAPPDATA",
  "XDG_CONFIG_HOME", "XDG_CACHE_HOME", "GH_CONFIG_DIR", "GH_HOST",
  "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY", "NO_PROXY", "SSL_CERT_FILE", "SSL_CERT_DIR",
  "LANG", "LC_ALL", "LC_CTYPE", "TZ",
]);
const GH_AUTHENTICATION = new Set([
  "GH_TOKEN", "GITHUB_TOKEN", "GH_ENTERPRISE_TOKEN", "GITHUB_ENTERPRISE_TOKEN",
  "DBUS_SESSION_BUS_ADDRESS",
]);

/** Selects tool runtime settings, with optional explicit or preconfigured gh authentication. */
export function toolEnvironment(env, token = null) {
  const selected = Object.fromEntries(Object.entries(env).filter(([name]) =>
    TOOL_ENVIRONMENT.has(name.toUpperCase()) || (token === "" && GH_AUTHENTICATION.has(name.toUpperCase())),
  ));
  if (token) selected.GH_TOKEN = token;
  return selected;
}

/** Reads a runner environment key using Windows-compatible casing. */
function environmentValue(env, name) {
  if (Object.hasOwn(env, name)) return env[name];
  return Object.entries(env).find(([key]) => key.toUpperCase() === name)?.[1];
}

/** Returns whether a path is the directory itself or one of its descendants. */
export function withinDirectory(directory, path) {
  const suffix = relative(directory, path);
  return suffix === "" || (suffix !== ".." && !suffix.startsWith(`..${sep}`) && !isAbsolute(suffix));
}

/** Retains a lexical boundary when its directory has not been created yet. */
function canonicalDirectory(path) {
  try {
    return realpathSync(path);
  } catch {
    return resolve(path);
  }
}

/** Resolves installed tools once and runs them with consistent paths, directory and environment. */
export function createToolRunner({ env = process.env, cwd = process.cwd(), workspace = process.cwd(), runner = spawnSync } = {}) {
  const roots = [workspace, environmentValue(env, "GITHUB_WORKSPACE")].filter(Boolean)
    .flatMap((path) => [resolve(path), canonicalDirectory(path)]);
  const outsideWorkspace = (path) => !roots.some((root) => withinDirectory(root, path));
  const {directories, invocationDirectories} = installedDirectories(env, outsideWorkspace);
  const tools = new Map();
  return (name, args, options = {}) => {
    if (!tools.has(name)) {
      tools.set(name, installedTool(name, invocationDirectories, outsideWorkspace));
    }
    const executable = tools.get(name);
    if (!executable) return { status: null, error: Object.assign(new Error(`${name} is unavailable`), { code: "ENOENT" }) };
    try {
      if (realpathSync(executable.invocation) !== executable.target) throw new Error("tool path changed");
    } catch {
      return { status: null, error: Object.assign(new Error(`${name} is unavailable`), { code: "ENOENT" }) };
    }
    const childEnv = {
      ...withoutVariables(options.env ?? toolEnvironment(env), ["PATH", "NoDefaultCurrentDirectoryInExePath"]),
      PATH: directories.join(delimiter),
    };
    if (process.platform === "win32") childEnv.NoDefaultCurrentDirectoryInExePath = "1";
    return runner(executable.invocation, args, { ...options, argv0: name, cwd, env: childEnv });
  };
}


/** Keep invocation spellings and canonical directories paired in PATH order. */
function installedDirectories(env, outsideWorkspace) {
  const directories = [];
  const invocationDirectories = [];
  for (const entry of (environmentValue(env, "PATH") || "").split(delimiter)) {
    const path = process.platform === "win32" ? entry.replace(/^"(.*)"$/, "$1") : entry;
    if (!isAbsolute(path) || !outsideWorkspace(resolve(path))) continue;
    try {
      const directory = realpathSync(path);
      if (outsideWorkspace(directory) && statSync(directory).isDirectory()) {
        directories.push(directory);
        invocationDirectories.push(resolve(path));
      }
    } catch { /* An absent PATH entry contributes no installed tools. */ }
  }
  return {directories, invocationDirectories};
}

/** Resolve the first executable outside every workspace boundary. */
function installedTool(name, invocationDirectories, outsideWorkspace) {
  let executable = null;
  for (const directory of invocationDirectories) {
    for (const suffix of process.platform === "win32" ? [".com", ".exe"] : [""]) {
      try {
        const invocation = join(directory, name + suffix);
        const candidate = realpathSync(invocation);
        if (!outsideWorkspace(candidate) || !statSync(candidate).isFile()) continue;
        accessSync(candidate, process.platform === "win32" ? constants.F_OK : constants.X_OK);
        executable = { invocation, target: candidate };
        break;
      } catch { /* Try the next installed candidate. */ }
    }
    if (executable) break;
  }
  return executable;
}
