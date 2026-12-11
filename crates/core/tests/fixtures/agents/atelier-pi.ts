// Atelier: tells the Atelier pane this pi session runs in what it is doing. Written by
// Atelier's Settings › Agents; disconnecting deletes this file.
import { spawn } from "node:child_process";

const ATL = "/Applications/Atelier.app/Contents/MacOS/atl";
// How Atelier brings a session back after a relaunch: typed into its pane's shell.
const RESUME = "pi --session {session}";

export default function (pi: any) {
  // Outside an Atelier pane there is nothing to tell.
  if (!process.env.TASK_ID || !process.env.ATELIER_PANE) return;
  // One call at a time, in pi's order: separate processes would arrive in any order. Never
  // awaited, so pi is never held up.
  let queue: Promise<void> = Promise.resolve();
  const status = (word: string, ctx: any, more: string[] = []) => {
    const session = ctx?.sessionManager?.getSessionId?.();
    const args = ["status", word, "--harness", "pi", "--resume", RESUME, ...(session ? ["--session", session] : []), ...more];
    queue = queue.then(() => new Promise<void>((done) => {
      // Its arguments as a list, never through a shell.
      const call = spawn(ATL, args, { stdio: "ignore" });
      call.on("exit", done);
      call.on("error", () => done());
    }));
  };
  pi.on("agent_start", (_event: any, ctx: any) => status("working", ctx));
  pi.on("agent_settled", (_event: any, ctx: any) => status("done", ctx));
  // Where it runs, and how a command ended: for Atelier's command log.
  const where = (ctx: any) => (ctx?.cwd ? ["--cwd", String(ctx.cwd)] : []);
  pi.on("tool_execution_start", (event: any, ctx: any) => {
    if (event.toolName === "bash") status("running", ctx, ["--command", String(event.args?.command ?? ""), ...where(ctx)]);
  });
  pi.on("tool_execution_end", (event: any, ctx: any) => {
    if (event.toolName !== "bash") return;
    const code = event.result?.structuredContent?.exit_code;
    const exit = typeof code === "number" ? ["--exit", String(code)] : [];
    const took = typeof event.durationMs === "number" ? ["--duration-ms", String(Math.round(event.durationMs))] : [];
    status("working", ctx, [...where(ctx), ...exit, ...took]);
  });
}
