# Security policy

Puntual holds a Woffu session that can sign working time on your behalf. A
vulnerability here can leak that session or sign at the wrong time, so please
report it privately.

## Supported versions

Puntual has not reached 1.0 and has no released versions yet. Only the latest
commit on `main` is supported; fixes are not backported.

## Reporting a vulnerability

**Do not open a public issue, pull request, or discussion for a security
problem.**

Report it privately through GitHub Security Advisories:

1. Go to the repository's [Security tab](https://github.com/danielbernalo/puntual/security).
2. Click **Report a vulnerability**.
3. Describe the problem, the impact, and the steps to reproduce it.

The report is visible only to you and the maintainer,
[@danielbernalo](https://github.com/danielbernalo). You will get an answer in
the advisory thread, and the fix is coordinated there before anything is
disclosed. Credit is given in the advisory and the changelog unless you prefer
otherwise.

## Scope

In scope:

- **Session token handling**: the `woffu.token` cookie leaking into logs, error
  messages, events sent to the UI, crash output, or anywhere outside the OS
  keychain.
- **Keychain storage**: the session stored under the wrong entry, readable by
  other users, or left behind after logging out.
- **Host allowlist**: the token sent to any host that is not an `https`
  `*.woffu.com` address, or a redirect that carries it elsewhere.
- **Embedded login**: the login window loading or trusting content outside
  Woffu, or Puntual picking up a cookie that is not a Woffu session.
- **Signing**: anything that makes Puntual sign twice, sign a past time without
  asking, or sign on a day the calendar marks as non-working.
- Dependencies, when a known vulnerability is reachable through Puntual.

Out of scope:

- Vulnerabilities in Woffu itself. Report those to Woffu.
- Attacks that require an already compromised user account or operating
  system.
- The legal question of whether automating signs is allowed for you; see the
  [Disclaimer](README.md#disclaimer).

## What never goes in a report, public or private

You do not need real credentials to show a vulnerability. Do not include:

- a real `woffu.token`, other cookies, or `Authorization` headers;
- `woffu-dump/` output or raw Woffu API responses;
- employee, user or company ids, names, email addresses, or your company's
  Woffu host.

Use placeholders such as `acme.woffu.com` and `1000001`, as the test fixtures
do. If you exposed a real token by mistake, treat it as compromised: remove it
wherever you posted it and end that Woffu session as soon as you can.
