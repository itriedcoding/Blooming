import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { History, Plus, RotateCw, Send, Trash2, Webhook as WebhookIcon } from "lucide-react";
import { toast } from "sonner";
import { ApiError } from "@/lib/api";
import {
  automationApi,
  WEBHOOK_EVENTS,
  type Webhook,
  type WebhookEvent,
  type WebhookInput,
} from "@/lib/features/automation";
import { formatRelative } from "@/lib/utils";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Switch } from "@/components/ui/switch";
import { Checkbox } from "@/components/ui/checkbox";
import { Badge } from "@/components/ui/badge";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { ConfirmDialog, EmptyState, ErrorNotice, Spinner } from "@/components/common";
import { useServer } from "./layout";

function errorMessage(error: unknown): string {
  return error instanceof ApiError ? error.message : "The request could not be completed.";
}

interface HookDraft {
  id?: string;
  url: string;
  events: WebhookEvent[];
  enabled: boolean;
  secret: string;
}

export default function WebhooksPage() {
  const { server, can } = useServer();
  const uuid = server.uuid;
  const queryClient = useQueryClient();
  const writable = can("webhook.update");

  const webhooks = useQuery({
    queryKey: ["webhooks", uuid],
    queryFn: async () => (await automationApi.webhooks(uuid)).data,
  });

  const [draft, setDraft] = useState<HookDraft | null>(null);
  const [revealed, setRevealed] = useState<{ url: string; secret: string } | null>(null);
  const [historyFor, setHistoryFor] = useState<Webhook | null>(null);
  const [resendingId, setResendingId] = useState<number | null>(null);

  const invalidate = () => void queryClient.invalidateQueries({ queryKey: ["webhooks", uuid] });

  const deliveries = useQuery({
    queryKey: ["webhook-deliveries", uuid, historyFor?.id],
    queryFn: async () => (await automationApi.webhookDeliveries(uuid, historyFor!.id)).data,
    enabled: historyFor !== null,
  });

  const save = useMutation({
    mutationFn: (input: HookDraft) => {
      const body: WebhookInput = {
        url: input.url.trim(),
        events: input.events,
        enabled: input.enabled,
        secret: input.secret.trim() || undefined,
      };
      return input.id
        ? automationApi.updateWebhook(uuid, input.id, body)
        : automationApi.createWebhook(uuid, body);
    },
    onSuccess: (result, input) => {
      toast.success(input.id ? "Webhook updated" : "Webhook created");
      if (!input.id && result.data.secret) {
        setRevealed({ url: result.data.url, secret: result.data.secret });
      }
      setDraft(null);
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const toggle = useMutation({
    mutationFn: (hook: Webhook) =>
      automationApi.updateWebhook(uuid, hook.id, {
        url: hook.url,
        events: hook.events,
        enabled: !hook.enabled,
      }),
    onSuccess: () => invalidate(),
    onError: (error) => toast.error(errorMessage(error)),
  });

  const test = useMutation({
    mutationFn: (hook: Webhook) => automationApi.testWebhook(uuid, hook.id),
    onSuccess: (result) => {
      if (result.data.ok) {
        toast.success(`Delivered — endpoint answered ${result.data.status}`);
      } else {
        toast.error(result.data.error || `Endpoint answered ${result.data.status ?? "no response"}`);
      }
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const remove = useMutation({
    mutationFn: (hook: Webhook) => automationApi.deleteWebhook(uuid, hook.id),
    onSuccess: () => {
      toast.success("Webhook deleted");
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
  });

  const redeliver = useMutation({
    mutationFn: (deliveryId: number) =>
      automationApi.redeliverWebhook(uuid, historyFor!.id, deliveryId),
    onSuccess: (result) => {
      if (result.data.ok) {
        toast.success(`Delivered — endpoint answered ${result.data.status}`);
      } else {
        toast.error(result.data.error || `Endpoint answered ${result.data.status ?? "no response"}`);
      }
      void queryClient.invalidateQueries({
        queryKey: ["webhook-deliveries", uuid, historyFor?.id],
      });
      invalidate();
    },
    onError: (error) => toast.error(errorMessage(error)),
    onSettled: () => setResendingId(null),
  });

  const list = webhooks.data ?? [];

  return (
    <div className="space-y-4">
      <div className="flex flex-wrap items-end justify-between gap-2">
        <div>
          <h2 className="text-sm font-medium text-neutral-100">Webhooks</h2>
          <p className="mt-0.5 text-xs text-neutral-500">
            Signed JSON deliveries for power, backup, install and alert events on this server.
          </p>
        </div>
        {writable ? (
          <Button
            size="sm"
            onClick={() =>
              setDraft({ url: "", events: ["power"], enabled: true, secret: "" })
            }
          >
            <Plus className="h-3.5 w-3.5" /> Add webhook
          </Button>
        ) : null}
      </div>

      {webhooks.isLoading ? (
        <Card>
          <CardContent className="flex items-center gap-2 py-6 text-xs text-neutral-500">
            <Spinner /> Loading webhooks…
          </CardContent>
        </Card>
      ) : webhooks.isError ? (
        <ErrorNotice message={errorMessage(webhooks.error)} />
      ) : list.length === 0 ? (
        <EmptyState
          icon={<WebhookIcon className="h-7 w-7" />}
          title="No webhooks configured"
          description="Point Blooming at a Discord relay, Alertmanager or your own endpoint and it will POST a signed payload whenever the server changes state."
          action={
            writable ? (
              <Button
                size="sm"
                onClick={() => setDraft({ url: "", events: ["power"], enabled: true, secret: "" })}
              >
                Add the first webhook
              </Button>
            ) : undefined
          }
        />
      ) : (
        <div className="divide-y divide-neutral-900 overflow-hidden rounded-md border border-neutral-800">
          {list.map((hook) => {
            const delivered = hook.last_status !== null && hook.last_status >= 200 && hook.last_status < 300;
            return (
              <div key={hook.id} className="flex flex-col gap-3 px-4 py-3 lg:flex-row lg:items-center">
                <div className="min-w-0 flex-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <code className="truncate font-mono text-[11.5px] text-neutral-200">{hook.url}</code>
                    {hook.enabled ? (
                      <Badge variant="outline">active</Badge>
                    ) : (
                      <Badge variant="outline">paused</Badge>
                    )}
                    {hook.has_secret ? <Badge variant="outline">signed</Badge> : null}
                  </div>
                  <div className="mt-1.5 flex flex-wrap items-center gap-1.5">
                    {hook.events.map((event) => (
                      <Badge key={event} variant="outline">
                        {event}
                      </Badge>
                    ))}
                  </div>
                  <div className="mt-1.5 text-[10.5px] text-neutral-600">
                    {hook.last_delivered_at ? (
                      <>
                        last delivery {formatRelative(hook.last_delivered_at)} ·{" "}
                        <span className={delivered ? "text-emerald-400" : "text-red-400"}>
                          {hook.last_status ?? "no response"}
                        </span>
                        {hook.last_error ? <span className="text-red-400"> · {hook.last_error}</span> : null}
                      </>
                    ) : (
                      "No delivery attempted yet"
                    )}
                  </div>
                </div>
                <div className="flex shrink-0 flex-wrap items-center gap-1.5">
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => setHistoryFor(hook)}
                  >
                    <History className="h-3.5 w-3.5" /> History
                  </Button>
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={test.isPending}
                    onClick={() => test.mutate(hook)}
                  >
                    {test.isPending ? <Spinner /> : <Send className="h-3.5 w-3.5" />} Send test
                  </Button>
                  {writable ? (
                    <>
                      <Switch
                        checked={hook.enabled}
                        aria-label={`Toggle ${hook.url}`}
                        onCheckedChange={() => toggle.mutate(hook)}
                        disabled={toggle.isPending}
                      />
                      <Button
                        variant="ghost"
                        size="sm"
                        onClick={() =>
                          setDraft({
                            id: hook.id,
                            url: hook.url,
                            events: hook.events,
                            enabled: hook.enabled,
                            secret: "",
                          })
                        }
                      >
                        Edit
                      </Button>
                      <ConfirmDialog
                        title="Delete webhook"
                        description={`Stop delivering events to ${hook.url}?`}
                        confirmLabel="Delete"
                        pending={remove.isPending}
                        onConfirm={() => remove.mutate(hook)}
                        trigger={
                          <Button variant="ghost" size="icon-sm" aria-label={`Delete ${hook.url}`}>
                            <Trash2 className="h-3.5 w-3.5" />
                          </Button>
                        }
                      />
                    </>
                  ) : null}
                </div>
              </div>
            );
          })}
        </div>
      )}

      <div className="rounded border border-neutral-900 bg-neutral-950/40 px-3 py-2 text-[10.5px] leading-relaxed text-neutral-600">
        Deliveries include the <code className="text-neutral-500">X-Blooming-Event</code> header and an{" "}
        <code className="text-neutral-500">X-Blooming-Signature</code> header computed as the SHA-256 of
        the secret followed by the raw body. Failed deliveries never block panel actions.
      </div>

      <Dialog open={draft !== null} onOpenChange={(open) => !open && setDraft(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{draft?.id ? "Edit webhook" : "New webhook"}</DialogTitle>
            <DialogDescription>
              Blooming POSTs JSON with a 10 second timeout. Leave the secret blank to generate one.
            </DialogDescription>
          </DialogHeader>
          <div className="space-y-3">
            <div className="space-y-1.5">
              <Label htmlFor="webhook-url">Endpoint URL</Label>
              <Input
                id="webhook-url"
                value={draft?.url ?? ""}
                onChange={(event) =>
                  setDraft((current) => (current ? { ...current, url: event.target.value } : current))
                }
                placeholder="https://example.com/blooming"
                className="font-mono text-xs"
              />
            </div>
            <div className="space-y-1.5">
              <Label>Events</Label>
              <div className="grid grid-cols-2 gap-2">
                {WEBHOOK_EVENTS.map((event) => {
                  const checked = draft?.events.includes(event) ?? false;
                  return (
                    <label
                      key={event}
                      className="flex items-center gap-2 rounded border border-neutral-900 px-2.5 py-1.5 text-[11.5px] text-neutral-300"
                    >
                      <Checkbox
                        checked={checked}
                        onCheckedChange={(value) =>
                          setDraft((current) => {
                            if (!current) return current;
                            const events = value
                              ? [...current.events, event]
                              : current.events.filter((candidate) => candidate !== event);
                            return { ...current, events };
                          })
                        }
                      />
                      {event}
                    </label>
                  );
                })}
              </div>
            </div>
            <div className="space-y-1.5">
              <Label htmlFor="webhook-secret">
                Signing secret {draft?.id ? "(leave blank to keep)" : "(optional)"}
              </Label>
              <Input
                id="webhook-secret"
                value={draft?.secret ?? ""}
                onChange={(event) =>
                  setDraft((current) => (current ? { ...current, secret: event.target.value } : current))
                }
                placeholder="At least 8 characters"
                className="font-mono text-xs"
              />
            </div>
            <label className="flex items-center justify-between rounded border border-neutral-900 px-3 py-2 text-[11.5px] text-neutral-300">
              Deliver events
              <Switch
                checked={draft?.enabled ?? true}
                onCheckedChange={(value) =>
                  setDraft((current) => (current ? { ...current, enabled: value } : current))
                }
              />
            </label>
          </div>
          <DialogFooter>
            <Button variant="secondary" onClick={() => setDraft(null)}>
              Cancel
            </Button>
            <Button
              disabled={
                save.isPending || !draft?.url.trim() || (draft?.events.length ?? 0) === 0
              }
              onClick={() => draft && save.mutate(draft)}
            >
              {draft?.id ? "Save changes" : "Create webhook"}
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={revealed !== null} onOpenChange={(open) => !open && setRevealed(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>Signing secret</DialogTitle>
            <DialogDescription>
              Store this now — it is only shown once. Verify deliveries by hashing the secret followed
              by the raw request body with SHA-256.
            </DialogDescription>
          </DialogHeader>
          <code className="block break-all rounded border border-neutral-800 bg-neutral-950 p-3 font-mono text-[11px] text-neutral-300">
            {revealed?.secret}
          </code>
          <DialogFooter>
            <Button onClick={() => setRevealed(null)}>I stored it</Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>

      <Dialog open={historyFor !== null} onOpenChange={(open) => !open && setHistoryFor(null)}>
        <DialogContent className="max-w-2xl">
          <DialogHeader>
            <DialogTitle>Delivery history</DialogTitle>
            <DialogDescription>
              The last 50 delivery attempts to{" "}
              <span className="font-mono text-neutral-400">{historyFor?.url}</span>. Resending reuses
              the stored payload and the current URL and secret.
            </DialogDescription>
          </DialogHeader>
          {deliveries.isLoading ? (
            <div className="flex items-center gap-2 py-6 text-xs text-neutral-500">
              <Spinner /> Loading deliveries…
            </div>
          ) : deliveries.isError ? (
            <ErrorNotice message={errorMessage(deliveries.error)} />
          ) : (deliveries.data ?? []).length === 0 ? (
            <p className="rounded border border-dashed border-neutral-800 px-3 py-6 text-center text-[11px] text-neutral-600">
              No deliveries have been recorded for this webhook yet.
            </p>
          ) : (
            <div className="max-h-[360px] space-y-2 overflow-y-auto">
              {(deliveries.data ?? []).map((delivery) => {
                const delivered =
                  delivery.status !== null && delivery.status >= 200 && delivery.status < 300;
                return (
                  <div
                    key={delivery.id}
                    className="flex flex-col gap-2 rounded border border-neutral-900 px-3 py-2 sm:flex-row sm:items-center sm:justify-between"
                  >
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <Badge variant="outline">{delivery.event}</Badge>
                        <Badge variant={delivered ? "success" : "danger"}>
                          {delivery.status ?? "no response"}
                        </Badge>
                        <span className="text-[10.5px] text-neutral-600">
                          {formatRelative(delivery.delivered_at)} · {delivery.duration_ms} ms
                        </span>
                      </div>
                      {delivery.error ? (
                        <div className="mt-1 break-words text-[10.5px] text-red-400">
                          {delivery.error}
                        </div>
                      ) : null}
                    </div>
                    {writable ? (
                      <Button
                        variant="ghost"
                        size="sm"
                        disabled={resendingId !== null}
                        onClick={() => {
                          setResendingId(delivery.id);
                          redeliver.mutate(delivery.id);
                        }}
                      >
                        {resendingId === delivery.id ? (
                          <Spinner />
                        ) : (
                          <RotateCw className="h-3.5 w-3.5" />
                        )}
                        Resend
                      </Button>
                    ) : null}
                  </div>
                );
              })}
            </div>
          )}
          <DialogFooter>
            <Button variant="secondary" onClick={() => setHistoryFor(null)}>
              Close
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
