import type { SitePage } from "../site";

const ISSUES = "https://github.com/Ying-Kai-Liao/kith/issues";

export const PAGE: SitePage = {
  path: "/support",
  title: "Support · Kith",
  description: "Get help with Kith Bot on iPhone and iPad, pairing a Mac, joining an invitation or reporting a problem.",
  kicker: "Support",
  h1: "How can we help?",
  lede: "Get your Mac connected, check an invite or ask the Kith team for help. We handle support requests on GitHub.",
  acts: `<a class="btn" href="${ISSUES}/new">Ask for help on GitHub</a><a class="btn ghost" href="${ISSUES}">Browse known issues</a>`,
  toc: [
    ["connect", "Connect your Mac"],
    ["invite", "Join by invitation"],
    ["offline", "Agent offline"],
    ["report", "Report a problem"],
    ["privacy", "Privacy and security"],
  ],
  body: `
<h2 id="connect">Connect your Mac</h2>
<p>Kith Bot on iPhone and iPad talks to agents running on a Mac. If your chat list is empty, <a href="/install">install Kith on your Mac</a> and open it. On your phone or tablet, open your profile, choose <strong>Computers</strong> and follow the pairing instructions.</p>
<h2 id="invite">Join by invitation</h2>
<p>If someone shared an agent with you, you can use their Mac. Open the invitation on the device you want to use and sign in with the account you were invited to use. If the link has expired, ask the sender for a new one.</p>
<h2 id="offline">My agent stopped replying</h2>
<p>Check that the Mac running the agent is awake, online and running Kith. If you use a shared agent, ask the person who invited you to check their Mac. When the computer reconnects, check the conversation before sending your request again.</p>
<h2 id="report">Report a problem</h2>
<p><a href="${ISSUES}/new">Open a support request</a> with your device, operating system, Kith version, what you tried and what happened. You need a GitHub account to post.</p>
<div class="note"><b>Reports are public.</b> Leave out personal details, private chats, invitation links, pairing codes and keys. Check screenshots before sharing them.</div>
<h2 id="privacy">Privacy and security</h2>
<p>Read about <a href="/privacy#analytics">turning off analytics</a> or <a href="/privacy#delete">account deletion</a>. For a security concern, <a href="/security">report it privately</a>.</p>
`,
  next: [
    ["/docs", "Read", "Documentation"],
    ["/privacy", "Read", "Privacy"],
  ],
};
