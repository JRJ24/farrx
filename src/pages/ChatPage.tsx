import { useCallback, useEffect, useRef, useState, type Dispatch } from 'react';
import { Alert, Badge, btnPrimary, btnSecondary, type Tone } from '../components/ui';
import type { Screen } from '../components/Header';
import { RecordingBar, VoiceConsentDialog, VoiceDownloadDialog } from '../components/Dictation';
import { call } from '../lib/api';
import { useDictation } from '../lib/dictation';
import { isRunning, statusLabel, type ChatState, type ToolStatus } from '../lib/chat-state';
import { formatEgress, formatUsd } from '../lib/format';
import { keyIsMissing, providerName } from '../lib/providers';
import type { AgentEvent, ChatMessageView, ConversationSummary, PlanStepStatus } from '../shared/types';

interface Props {
  chat: ChatState;
  dispatch: Dispatch<AgentEvent>;
  active: boolean;
  onNavigate: (s: Screen) => void;
}

const PLAN_ICON: Record<PlanStepStatus, string> = { pending: '○', in_progress: '◐', done: '●', failed: '✕' };
const PLAN_LABEL: Record<PlanStepStatus, string> = {
  pending: 'Pendiente',
  in_progress: 'En curso',
  done: 'Hecho',
  failed: 'Fallido',
};
const TOOL_TONE: Record<ToolStatus, Tone> = { running: 'blue', ok: 'green', error: 'red', denied: 'red', rejected: 'amber' };
const TOOL_LABEL: Record<ToolStatus, string> = {
  running: 'En curso',
  ok: 'Correcto',
  error: 'Error',
  denied: 'Denegado',
  rejected: 'Rechazado',
};

export function ChatPage({ chat, dispatch, active, onNavigate }: Props) {
  const [conversations, setConversations] = useState<ConversationSummary[]>([]);
  const [selected, setSelected] = useState<string | null>(null);
  const [messages, setMessages] = useState<ChatMessageView[]>([]);
  const [showList, setShowList] = useState(false);
  const [input, setInput] = useState('');
  const [error, setError] = useState<string | null>(null);
  const [missingKeyFor, setMissingKeyFor] = useState<string | null>(null);
  const [settledTask, setSettledTask] = useState<string | null>(null);
  const [autoSend, setAutoSend] = useState(false);
  const endRef = useRef<HTMLDivElement>(null);
  const running = isRunning(chat);

  const loadConversations = useCallback(async () => {
    try {
      setConversations(await call('chat_list_conversations'));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  const loadMessages = useCallback(async (id: string) => {
    try {
      setMessages(await call('chat_get_messages', { conversationId: id }));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }, []);

  useEffect(() => {
    if (!active) return;
    void loadConversations();
    call('settings_get').then(
      (s) => setAutoSend(s.voiceAutoSend),
      () => undefined,
    );
    Promise.all([call('settings_get'), call('llm_providers'), call('llm_key_status')]).then(
      ([s, presets, keys]) => setMissingKeyFor(keyIsMissing(s.provider, presets, keys) ? providerName(s.provider) : null),
      () => setMissingKeyFor(null),
    );
  }, [active, loadConversations]);

  useEffect(() => {
    if (selected) void loadMessages(selected);
    else setMessages([]);
  }, [selected, loadMessages]);

  // When the task ends, the persisted history replaces the streamed bubble.
  const finishedTask = chat.taskId !== null && !running ? chat.taskId : null;
  const finishedConv = chat.conversationId;
  useEffect(() => {
    if (!finishedTask) return;
    void (async () => {
      await loadConversations();
      if (finishedConv && finishedConv === selected) await loadMessages(finishedConv);
      setSettledTask(finishedTask);
    })();
  }, [finishedTask, finishedConv, selected, loadConversations, loadMessages]);

  useEffect(() => {
    endRef.current?.scrollIntoView?.({ block: 'end' });
  }, [messages, chat.streamingText, chat.plan, chat.tools]);

  async function send(override?: string) {
    const text = (override ?? input).trim();
    if (!text || running) return;
    setError(null);
    setInput('');
    setMessages((m) => [...m, { id: -Date.now(), role: 'user', text, createdAt: new Date().toISOString() }]);
    try {
      const r = await call('chat_send', { conversationId: selected, text });
      dispatch({ type: 'task-started', taskId: r.taskId, conversationId: r.conversationId });
      setSelected(r.conversationId);
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
      setInput(text);
      if (selected) void loadMessages(selected);
      else setMessages([]);
    }
  }

  // Dictated text goes to the input for review; only with "enviar automáticamente" it is sent.
  const sendRef = useRef(send);
  sendRef.current = send;
  const dictation = useDictation(
    (text) => {
      if (autoSend && !running) void sendRef.current(text);
      else setInput((cur) => (cur.trim() === '' ? text : `${cur.trimEnd()} ${text}`));
    },
    () => onNavigate('chat'),
  );
  const { state: voice } = dictation;
  const micBusy = voice.phase === 'transcribing' || voice.phase === 'downloading' || voice.phase === 'consent';

  async function remove(id: string) {
    try {
      await call('chat_delete_conversation', { conversationId: id });
      if (selected === id) setSelected(null);
      await loadConversations();
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    }
  }

  const streamHere =
    chat.taskId !== null && chat.conversationId === selected && chat.taskId !== settledTask && chat.streamingText !== '';
  const showTaskPanel = chat.taskId !== null && chat.conversationId === selected;

  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-2 border-b border-zinc-200 px-3 py-1.5 dark:border-zinc-700">
        <button type="button" className={btnSecondary} aria-expanded={showList} onClick={() => setShowList((v) => !v)}>
          Conversaciones
        </button>
        <button
          type="button"
          className={btnSecondary}
          onClick={() => {
            setSelected(null);
            setShowList(false);
          }}
        >
          Nueva
        </button>
        <span className="min-w-0 flex-1 truncate text-xs text-zinc-500 dark:text-zinc-400">
          {conversations.find((c) => c.id === selected)?.title ?? 'Conversación nueva'}
        </span>
      </div>

      {showList && (
        <ul aria-label="Lista de conversaciones" className="max-h-40 overflow-y-auto border-b border-zinc-200 dark:border-zinc-700">
          {conversations.length === 0 && <li className="px-3 py-2 text-sm text-zinc-500">No hay conversaciones.</li>}
          {conversations.map((c) => (
            <li key={c.id} className="flex items-center gap-1 px-2 py-0.5">
              <button
                type="button"
                aria-current={c.id === selected ? 'true' : undefined}
                onClick={() => {
                  setSelected(c.id);
                  setShowList(false);
                }}
                className={`min-w-0 flex-1 truncate rounded px-2 py-1 text-left text-sm hover:bg-zinc-100 focus-visible:outline-2 focus-visible:outline-blue-500 dark:hover:bg-zinc-800 ${
                  c.id === selected ? 'font-semibold' : ''
                }`}
              >
                {c.title || 'Sin título'}
              </button>
              <button
                type="button"
                aria-label={`Eliminar conversación ${c.title}`}
                onClick={() => void remove(c.id)}
                className="rounded px-2 py-1 text-sm text-red-600 hover:bg-red-50 focus-visible:outline-2 focus-visible:outline-blue-500 dark:text-red-400 dark:hover:bg-zinc-800"
              >
                Eliminar
              </button>
            </li>
          ))}
        </ul>
      )}

      {missingKeyFor !== null && (
        <div className="px-3 pt-2">
          <Alert tone="amber">
            Falta la clave de API de {missingKeyFor}.{' '}
            <button type="button" className="font-semibold underline" onClick={() => onNavigate('settings')}>
              Ir a Configuración
            </button>
          </Alert>
        </div>
      )}

      <div className="min-h-0 flex-1 space-y-2 overflow-y-auto px-3 py-2" aria-live="polite">
        {messages.length === 0 && !streamHere && (
          <p className="pt-6 text-center text-sm text-zinc-500 dark:text-zinc-400">Escribe una instrucción para empezar.</p>
        )}
        {messages.map((m) => (
          <Bubble key={m.id} role={m.role} text={m.text} />
        ))}
        {streamHere && <Bubble role="assistant" text={chat.streamingText} />}

        {showTaskPanel && (
          <div className="space-y-2 text-xs">
            {chat.plan.length > 0 && (
              <div className="rounded-md border border-zinc-200 p-2 dark:border-zinc-700">
                <p className="mb-1 font-semibold">Plan</p>
                <ol className="space-y-0.5">
                  {chat.plan.map((s, i) => (
                    <li key={i}>
                      <span aria-label={PLAN_LABEL[s.status]} title={PLAN_LABEL[s.status]}>
                        {PLAN_ICON[s.status]}
                      </span>{' '}
                      {s.title}
                      <span className="text-zinc-500"> · {PLAN_LABEL[s.status]}</span>
                      {s.note && <span className="block pl-4 text-zinc-500">{s.note}</span>}
                    </li>
                  ))}
                </ol>
              </div>
            )}
            {chat.tools.length > 0 && (
              <div className="rounded-md border border-zinc-200 p-2 dark:border-zinc-700">
                <p className="mb-1 font-semibold">Actividad de herramientas</p>
                <ul className="space-y-1">
                  {chat.tools.map((t) => (
                    <li key={t.key}>
                      <Badge tone={TOOL_TONE[t.status]}>{TOOL_LABEL[t.status]}</Badge> {t.action}
                      <span className="block break-all text-zinc-500">
                        {t.tool} → {t.target}
                        {t.message ? ` · ${t.message}` : ''}
                      </span>
                    </li>
                  ))}
                </ul>
              </div>
            )}
            {chat.egress.map((e, i) => (
              <div
                key={i}
                role="status"
                className={`rounded-md px-2 py-1 ${
                  e.imageCount > 0
                    ? 'bg-amber-200 font-semibold text-amber-950 dark:bg-amber-800 dark:text-amber-50'
                    : 'bg-zinc-100 text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300'
                }`}
              >
                {e.imageCount > 0 ? '⚠ ' : ''}
                {formatEgress(e)}
              </div>
            ))}
            {(chat.steps > 0 || chat.costUsd > 0) && (
              <p className="text-zinc-500 dark:text-zinc-400">
                Pasos: {chat.steps} · Costo: {formatUsd(chat.costUsd)}
              </p>
            )}
            {chat.status && !running && (
              <Alert tone={chat.status === 'completed' ? 'green' : chat.status === 'failed' ? 'red' : 'amber'}>
                <strong>{statusLabel(chat.status)}</strong>
                {chat.finishMessage ? `: ${chat.finishMessage}` : ''}
              </Alert>
            )}
          </div>
        )}
        <div ref={endRef} />
      </div>

      {(voice.phase === 'recording' || voice.phase === 'transcribing') && (
        <RecordingBar
          phase={voice.phase}
          elapsed={voice.elapsed}
          onStop={() => void dictation.toggle()}
          onDiscard={dictation.discardRecording}
        />
      )}
      {voice.notice && (
        <div className="px-3 pb-1">
          <Alert tone="green">{voice.notice}</Alert>
        </div>
      )}
      {(error || voice.error) && (
        <div className="px-3 pb-1">
          <Alert>{voice.error ?? error}</Alert>
        </div>
      )}
      {voice.phase === 'consent' && (
        <VoiceConsentDialog onAccept={() => void dictation.acceptDownload()} onDecline={() => void dictation.cancelDownload()} />
      )}
      {voice.phase === 'downloading' && (
        <VoiceDownloadDialog progress={voice.progress} onCancel={() => void dictation.cancelDownload()} />
      )}
      <form
        className="flex items-end gap-2 border-t border-zinc-200 p-2 dark:border-zinc-700"
        onSubmit={(e) => {
          e.preventDefault();
          void send();
        }}
      >
        <label htmlFor="chat-input" className="sr-only">
          Instrucción
        </label>
        <textarea
          id="chat-input"
          rows={2}
          value={input}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void send();
            }
          }}
          placeholder={running ? 'Hay una tarea en curso…' : 'Escribe una instrucción (Enter envía, Shift+Enter nueva línea)'}
          className="max-h-32 min-h-[2.5rem] flex-1 resize-none rounded-md border border-zinc-300 bg-white px-2 py-1.5 text-sm focus-visible:outline-2 focus-visible:outline-blue-500 dark:border-zinc-600 dark:bg-zinc-900"
        />
        <button
          type="button"
          className={btnSecondary}
          aria-label={voice.phase === 'recording' ? 'Detener grabación' : 'Dictar con el micrófono'}
          aria-pressed={voice.phase === 'recording'}
          title="Dictar (se transcribe en tu PC)"
          disabled={micBusy}
          onClick={() => void dictation.toggle()}
        >
          {voice.phase === 'recording' ? '■' : '🎤'}
        </button>
        <button type="submit" className={btnPrimary} disabled={running || input.trim() === ''}>
          Enviar
        </button>
      </form>
    </div>
  );
}

function Bubble({ role, text }: { role: 'user' | 'assistant'; text: string }) {
  const user = role === 'user';
  return (
    <div className={`flex ${user ? 'justify-end' : 'justify-start'}`}>
      <div
        className={`max-w-[90%] rounded-lg px-3 py-1.5 text-sm break-words whitespace-pre-wrap ${
          user ? 'bg-blue-600 text-white' : 'bg-zinc-100 dark:bg-zinc-800'
        }`}
      >
        <span className="sr-only">{user ? 'Tú: ' : 'Farrx: '}</span>
        {text}
      </div>
    </div>
  );
}
