import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { FitAddon } from "@xterm/addon-fit";
import { Terminal } from "@xterm/xterm";
import {
  ChevronDown,
  ChevronUp,
  Download,
  Eraser,
  History as HistoryIcon,
  RefreshCw,
  Send,
  Trash2,
  TriangleAlert,
} from "lucide-react";
import { toast } from "sonner";
import { automationApi } from "@/lib/features/automation";
import { formatBytes, formatDuration, formatMegabytes, percent, formatRelative } from "@/lib/utils";
import type { Utilization } from "@/lib/types";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { ConfirmDialog, Meter, Spinner } from "@/components/common";
import { useServer } from "./layout";

export default function ConsolePage() {
  const { server, utilization, can } = useServer();
  const queryClient = useQueryClient();
  const containerRef = useRef<HTMLDivElement>(null);
  const terminalRef = useRef<Terminal | null>(null);
  const fitRef = useRef<FitAddon | null>(null);
  const socketRef = useRef<WebSocket | null>(null);
  const historyRef = useRef<string[]>([]);
  const historyIndex = useRef(-1);
  const [generation, setGeneration] = useState(0);
  const [connected, setConnected] = useState(false);
  const [command, setCommand] = useState("");
  const [historyOpen, setHistoryOpen] = useState(false);

  const enabled = server.install_status === "success" && !server.suspended && can("control.console");

  const history = useQuery({
    queryKey: ["command-history", server.uuid],
    queryFn: async () => (await automationApi.history(server.uuid)).data,
    enabled: enabled && can("snippet.read"),
    refetchInterval: historyOpen ? 15_000 : false,
  });

  const clearHistory = useMutation({
    mutationFn: () => automationApi.clearHistory(server.uuid),
    onSuccess: (result) => {
      toast.success(`Cleared ${result.data.removed} recorded command${result.data.removed === 1 ? "" : "s"}`);
      void queryClient.invalidateQueries({ queryKey: ["command-history", server.uuid] });
    },
    onError: () => toast.error("Unable to clear the command history"),
  });

  useEffect(() => {
    if (!enabled || !containerRef.current) return;
    const terminal = new Terminal({
      convertEol: true,
      cursorBlink: true,
      disableStdin: true,
      fontSize: 12.5,
      fontFamily:
        'ui-monospace, SFMono-Regular, Menlo, Consolas, "Liberation Mono", monospace',
      lineHeight: 1.35,
      scrollback: 5_000,
      theme: {
        background: "#08080a",
        foreground: "#d4d4d8",
        cursor: "#ffffff",
        selectionBackground: "#3f3f46",
        black: "#18181b",
        brightBlack: "#52525b",
        red: "#f87171",
        brightRed: "#fca5a5",
        green: "#4ade80",
        brightGreen: "#86efac",
        yellow: "#facc15",
        brightYellow: "#fde047",
        blue: "#60a5fa",
        brightBlue: "#93c5fd",
        magenta: "#c084fc",
        brightMagenta: "#d8b4fe",
        cyan: "#22d3ee",
        brightCyan: "#67e8f9",
        white: "#e4e4e7",
        brightWhite: "#fafafa",
      },
    });
    const fit = new FitAddon();
    terminal.loadAddon(fit);
    terminal.open(containerRef.current);
    terminal.writeln("\x1b[38;5;240mBlooming console\x1b[0m");
    terminal.writeln("\x1b[38;5;240mConnecting to node stream…\x1b[0m");
    terminalRef.current = terminal;
    fitRef.current = fit;

    const resize = () => {
      try {
        fit.fit();
      } catch {
        // the element may be hidden mid-transition
      }
    };
    resize();
    const observer = new ResizeObserver(resize);
    observer.observe(containerRef.current);

    return () => {
      observer.disconnect();
      terminal.dispose();
      terminalRef.current = null;
      fitRef.current = null;
    };
  }, [enabled]);

  useEffect(() => {
    if (!enabled) return;
    let cancelled = false;
    let socket: WebSocket | null = null;
    let retry: number | undefined;

    const connect = () => {
      if (cancelled) return;
      const protocol = window.location.protocol === "https:" ? "wss:" : "ws:";
      socket = new WebSocket(
        `${protocol}//${window.location.host}/api/client/servers/${server.uuid}/console/ws`,
      );
      socketRef.current = socket;

      socket.onopen = () => {
        if (cancelled) return;
        setConnected(true);
        terminalRef.current?.writeln("\x1b[38;5;114m● connected\x1b[0m");
      };

      socket.onmessage = (event) => {
        try {
          const message = JSON.parse(event.data as string) as {
            event?: string;
            data?: unknown;
          };
          if (message.event === "console" && typeof message.data === "string") {
            terminalRef.current?.write(message.data.endsWith("\n") ? message.data : `${message.data}\r\n`);
          } else if (message.event === "stats" && message.data) {
            queryClient.setQueryData(["server-util", server.uuid], message.data as Utilization);
          } else if (message.event === "status" && typeof message.data === "string") {
            terminalRef.current?.writeln(`\x1b[38;5;244m· state: ${message.data}\x1b[0m`);
            void queryClient.invalidateQueries({ queryKey: ["server", server.uuid] });
          } else if (message.event === "error" && typeof message.data === "string") {
            terminalRef.current?.writeln(`\x1b[38;5;203m${message.data}\x1b[0m`);
          }
        } catch {
          if (typeof event.data === "string") terminalRef.current?.write(event.data);
        }
      };

      socket.onclose = () => {
        socketRef.current = null;
        if (cancelled) return;
        setConnected(false);
        terminalRef.current?.writeln("\x1b[38;5;240mConnection closed. Retrying in 3s…\x1b[0m");
        retry = window.setTimeout(connect, 3_000);
      };

      socket.onerror = () => {
        socket?.close();
      };
    };

    connect();

    return () => {
      cancelled = true;
      if (retry) window.clearTimeout(retry);
      socket?.close();
      socketRef.current = null;
      setConnected(false);
    };
  }, [enabled, generation, queryClient, server.uuid]);

  const downloadLog = () => {
    const terminal = terminalRef.current;
    if (!terminal) return;
    const buffer = terminal.buffer.active;
    const lines: string[] = [];
    for (let index = 0; index < buffer.length; index += 1) {
      lines.push(buffer.getLine(index)?.translateToString(true) ?? "");
    }
    while (lines.length > 0 && lines[lines.length - 1] === "") lines.pop();
    const blob = new Blob([lines.join("\n")], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = `${server.name.replace(/[^a-z0-9-_]+/gi, "-")}-console.log`;
    anchor.click();
    URL.revokeObjectURL(url);
    toast.success("Console log downloaded");
  };

  const send = () => {
    const value = command.trim();
    if (!value) return;
    const socket = socketRef.current;
    if (!socket || socket.readyState !== WebSocket.OPEN) {
      toast.error("Console is not connected");
      return;
    }
    socket.send(JSON.stringify({ event: "command", data: value }));
    historyRef.current = [value, ...historyRef.current].slice(0, 50);
    historyIndex.current = -1;
    setCommand("");
    void queryClient.invalidateQueries({ queryKey: ["command-history", server.uuid] });
  };

  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (event.key === "Enter") {
      event.preventDefault();
      send();
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      if (historyRef.current.length === 0) return;
      historyIndex.current = Math.min(historyIndex.current + 1, historyRef.current.length - 1);
      setCommand(historyRef.current[historyIndex.current] ?? "");
    } else if (event.key === "ArrowDown") {
      event.preventDefault();
      historyIndex.current = Math.max(historyIndex.current - 1, -1);
      setCommand(historyIndex.current === -1 ? "" : historyRef.current[historyIndex.current] ?? "");
    }
  };

  if (!enabled) {
    return (
      <Card>
        <CardContent className="space-y-3 p-5">
          <div className="flex items-center gap-2 text-sm text-neutral-200">
            <TriangleAlert className="h-4 w-4 text-amber-400" />
            {server.suspended ? "Server suspended" : "Console unavailable during installation"}
          </div>
          <p className="max-w-2xl text-xs leading-relaxed text-neutral-500">
            {server.suspended
              ? "The console is disabled while the server is suspended. Contact an administrator to restore access."
              : "The installation has not finished yet, so the daemon is not accepting console connections. The log below is captured from the install container."}
          </p>
          <pre className="max-h-[420px] overflow-auto rounded border border-neutral-800 bg-neutral-950/70 p-3 font-mono text-[11px] leading-relaxed text-neutral-400">
            {server.install_log || "No install output has been recorded yet."}
          </pre>
        </CardContent>
      </Card>
    );
  }

  const stats = utilization;

  return (
    <div className="space-y-3">
      <div className="grid grid-cols-2 gap-2 lg:grid-cols-4">
        <div className="rounded border border-neutral-900 bg-neutral-950/50 px-3 py-2.5">
          <Meter
            label="CPU"
            value={stats?.cpu_percent ?? 0}
            total={100}
            detail={`${(stats?.cpu_percent ?? 0).toFixed(1)}%`}
          />
        </div>
        <div className="rounded border border-neutral-900 bg-neutral-950/50 px-3 py-2.5">
          <Meter
            label="Memory"
            value={stats?.memory_bytes ?? 0}
            total={Math.max(server.limits.memory_mb * 1024 * 1024, 1)}
            detail={`${formatBytes(stats?.memory_bytes ?? 0)} / ${formatMegabytes(server.limits.memory_mb)}`}
          />
        </div>
        <div className="rounded border border-neutral-900 bg-neutral-950/50 px-3 py-2.5">
          <Meter
            label="Disk"
            value={stats?.disk_bytes ?? 0}
            total={Math.max(server.limits.disk_mb * 1024 * 1024, 1)}
            detail={`${formatBytes(stats?.disk_bytes ?? 0)} / ${formatMegabytes(server.limits.disk_mb)}`}
          />
        </div>
        <div className="rounded border border-neutral-900 bg-neutral-950/50 px-3 py-2.5">
          <div className="text-[10px] uppercase tracking-[0.08em] text-neutral-600">Uptime</div>
          <div className="tabular mt-1 text-[13px] text-neutral-300">
            {formatDuration(stats?.uptime_seconds ?? 0)}
          </div>
          <div className="mt-1 text-[10px] text-neutral-600">
            ↓ {formatBytes(stats?.network_rx_bytes ?? 0)} · ↑ {formatBytes(stats?.network_tx_bytes ?? 0)}
          </div>
        </div>
      </div>

      <div className="overflow-hidden rounded-md border border-neutral-800 bg-background">
        <div className="flex items-center justify-between border-b border-neutral-900 bg-neutral-950/60 px-3 py-2">
          <div className="flex items-center gap-2 text-[10px] uppercase tracking-[0.1em] text-neutral-500">
            <span
              className={`h-1.5 w-1.5 rounded-full ${connected ? "bg-emerald-400" : "bg-neutral-600"}`}
            />
            {connected ? "Live" : "Reconnecting"}
            <span className="ml-1 text-neutral-800">|</span>
            <span className="normal-case tracking-normal text-neutral-600">
              cpu quota {server.limits.cpu_percent}% · {percent(stats?.memory_bytes ?? 0, Math.max(server.limits.memory_mb * 1024 * 1024, 1)).toFixed(0)}% memory
            </span>
          </div>
          <div className="flex items-center gap-1">
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="Download console log"
              title="Download console log"
              onClick={downloadLog}
            >
              <Download className="h-3.5 w-3.5" />
            </Button>
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="Clear console"
              onClick={() => terminalRef.current?.clear()}
            >
              <Eraser className="h-3.5 w-3.5" />
            </Button>
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label="Reconnect console"
              onClick={() => setGeneration((value) => value + 1)}
            >
              <RefreshCw className="h-3.5 w-3.5" />
            </Button>
          </div>
        </div>
        <div ref={containerRef} className="h-[480px] w-full p-2" />
      </div>

      <div className="flex items-center gap-2">
        <Input
          value={command}
          onChange={(event) => setCommand(event.target.value)}
          onKeyDown={onKeyDown}
          placeholder={connected ? "Send a command to the server…" : "Waiting for the console connection…"}
          className="font-mono text-xs"
          disabled={!connected}
        />
        <Button onClick={send} disabled={!connected || !command.trim()} size="sm">
          <Send className="h-3.5 w-3.5" /> Send
        </Button>
      </div>
      {can("snippet.read") ? (
        <Card>
          <button
            type="button"
            className="flex w-full items-center justify-between px-3 py-2 text-left"
            onClick={() => setHistoryOpen((current) => !current)}
            aria-expanded={historyOpen}
          >
            <span className="flex items-center gap-2 text-[11px] uppercase tracking-[0.1em] text-neutral-500">
              <HistoryIcon className="h-3.5 w-3.5" />
              Command history
              <span className="normal-case tracking-normal text-neutral-700">
                {(history.data ?? []).length} recorded · click to reuse
              </span>
            </span>
            {historyOpen ? (
              <ChevronUp className="h-3.5 w-3.5 text-neutral-600" />
            ) : (
              <ChevronDown className="h-3.5 w-3.5 text-neutral-600" />
            )}
          </button>
          {historyOpen ? (
            <div className="border-t border-neutral-900">
              {history.isLoading ? (
                <div className="flex items-center gap-2 px-3 py-3 text-[11px] text-neutral-500">
                  <Spinner /> Loading history…
                </div>
              ) : (history.data ?? []).length === 0 ? (
                <p className="px-3 py-3 text-[11px] text-neutral-600">
                  Commands sent through this panel appear here so you can replay them later.
                </p>
              ) : (
                <>
                  <div className="max-h-56 divide-y divide-neutral-900 overflow-y-auto">
                    {(history.data ?? []).map((entry) => (
                      <button
                        key={entry.id}
                        type="button"
                        className="flex w-full items-center justify-between gap-3 px-3 py-1.5 text-left transition-colors hover:bg-neutral-900/50"
                        onClick={() => setCommand(entry.command)}
                        title="Use this command"
                      >
                        <code className="truncate font-mono text-[11px] text-neutral-300">
                          {entry.command}
                        </code>
                        <span className="shrink-0 text-[10px] text-neutral-700">
                          {entry.username ?? "system"} · {formatRelative(entry.created_at)}
                        </span>
                      </button>
                    ))}
                  </div>
                  {can("snippet.update") ? (
                    <div className="flex justify-end border-t border-neutral-900 px-3 py-2">
                      <ConfirmDialog
                        title="Clear command history"
                        description="Remove every recorded command for this server? Snippets are kept."
                        confirmLabel="Clear history"
                        pending={clearHistory.isPending}
                        onConfirm={() => clearHistory.mutate()}
                        trigger={
                          <Button variant="ghost" size="sm">
                            <Trash2 className="h-3.5 w-3.5" /> Clear
                          </Button>
                        }
                      />
                    </div>
                  ) : null}
                </>
              )}
            </div>
          ) : null}
        </Card>
      ) : null}

      <p className="text-[10px] text-neutral-700">
        Use ↑ and ↓ for the console buffer. Output is streamed directly from the daemon; it is not
        stored after the session closes.
      </p>
    </div>
  );
}
