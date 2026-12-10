import { isIPv6 } from "node:net";

const SSH_NAME = /^[\da-z._][\da-z._-]*$/i;

type SshHost = { hostName: unknown; user?: unknown; port?: unknown };

function parseHost(authority: string): SshHost {
  const at = authority.indexOf("@");
  const user = at < 0 ? undefined : authority.slice(0, at);
  const address = authority.slice(at + 1);
  if (isIPv6(address)) return { hostName: address, user };

  const [, ipv6, name, port] = /^(?:\[([^\]]+)\]|([^:]+))(?::(\d+))?$/.exec(address) ?? [];
  return {
    hostName: ipv6 && isIPv6(ipv6) ? ipv6 : name,
    user,
    port: port === undefined ? undefined : Number(port),
  };
}

function decodeHost(authority: string): SshHost {
  // Remote - SSH uses hex JSON when the connection includes user or port details.
  if (/^7b(?:[\da-f]{2})*7d$/i.test(authority)) {
    try {
      const options = JSON.parse(Buffer.from(authority, "hex").toString("utf8"));
      if (options.hostName) return options;
    } catch {
      // A plain SSH alias can also look like hex.
    }
  }
  return parseHost(authority);
}

export function sshTarget(authority: string, path: string): string | undefined {
  const prefix = "ssh-remote+";
  if (!authority.startsWith(prefix) || !path.startsWith("/")) return;

  const { hostName, user, port } = decodeHost(authority.slice(prefix.length));
  const ipv6 = typeof hostName === "string" && !hostName.includes("%") && isIPv6(hostName);
  if (
    typeof hostName !== "string" ||
    (!ipv6 && !SSH_NAME.test(hostName)) ||
    (user !== undefined && (typeof user !== "string" || !SSH_NAME.test(user))) ||
    (port !== undefined && (typeof port !== "number" || !Number.isInteger(port) || port < 1 || port > 65535))
  ) {
    throw new Error("Invalid Remote - SSH address.");
  }

  const host = ipv6 ? `[${hostName}]` : hostName;
  const login = user === undefined ? host : `${user}@${host}`;
  // GitUI treats /~ as a home-relative path; keep VS Code's path absolute.
  const absolutePath = path.startsWith("/~") ? `/.${path}` : path;
  const encodedPath = absolutePath.split("/").map(encodeURIComponent).join("/");
  return `ssh://${login}${port === undefined ? "" : `:${port}`}${encodedPath}`;
}
