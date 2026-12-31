import type {
  AgentEvent,
  ConfirmationRequest,
  EgressEntry,
  PlanStep,
  TaskStatus,
} from '../shared/types';

export type ToolStatus = 'running' | 'ok' | 'error' | 'denied' | 'rejected';

export interface ToolActivity {
  key: number;
  tool: string;
  action: string;
  target: string;
  status: ToolStatus;
  message?: string;
}

export type EgressNotice = Omit<EgressEntry, 'id'>;

export interface ChatState {
  taskId: string | null;
  conversationId: string | null;
  status: TaskStatus | null;
  streamingText: string;
  plan: PlanStep[];
  tools: ToolActivity[];
  /** FIFO: the first element is the one shown. */
  confirmQueue: ConfirmationRequest[];
  egress: EgressNotice[];
  steps: number;
  costUsd: number;
  finishMessage: string | null;
  nextToolKey: number;
}

export const initialChatState: ChatState = {
  taskId: null,
  conversationId: null,
  status: null,
  streamingText: '',
  plan: [],
  tools: [],
  confirmQueue: [],
  egress: [],
  steps: 0,
  costUsd: 0,
  finishMessage: null,
  nextToolKey: 1,
};

/** True when this egress notice carries screenshots (S11): the UI highlights it. */
export function isScreenshotEgress(entry: Pick<EgressNotice, 'imageCount'>): boolean {
  return entry.imageCount > 0;
}

/** Total screenshots sent to the API during the current task. */
export function screenshotCount(state: ChatState): number {
  return state.egress.reduce((n, e) => n + (e.imageCount > 0 ? e.imageCount : 0), 0);
}

/** Does approving this confirmation send a screenshot to the API? Decided by the tool, not by text. */
export function isScreenshotConfirmation(request: Pick<ConfirmationRequest, 'tool'>): boolean {
  return request.tool === 'screen_capture';
}

export function isRunning(state: ChatState): boolean {
  return state.status === 'running';
}

const STATUS_LABELS: Record<TaskStatus, string> = {
  running: 'En curso',
  completed: 'Completada',
  waiting_user: 'Esperando tu respuesta',
  stopped: 'Detenida',
  failed: 'Fallida',
  limit_reached: 'Límite alcanzado',
};

export function statusLabel(status: TaskStatus): string {
  return STATUS_LABELS[status];
}

/**
 * Reducer driven by agent events. Events of a task other than the current
 * one (or arriving before task-started) are ignored. The exception is
 * confirm-request: it is always queued, because the Rust side blocks waiting
 * for an answer and a hidden request would stall it until timeout.
 */
export function chatReducer(state: ChatState, event: AgentEvent): ChatState {
  switch (event.type) {
    case 'task-started': {
      if (state.taskId === event.taskId) {
        return { ...state, conversationId: event.conversationId };
      }
      return {
        ...initialChatState,
        taskId: event.taskId,
        conversationId: event.conversationId,
        status: 'running',
        confirmQueue: state.confirmQueue,
      };
    }
    case 'confirm-request': {
      if (state.confirmQueue.some((r) => r.id === event.request.id)) return state;
      return { ...state, confirmQueue: [...state.confirmQueue, event.request] };
    }
    case 'confirm-resolved': {
      if (!state.confirmQueue.some((r) => r.id === event.id)) return state;
      return { ...state, confirmQueue: state.confirmQueue.filter((r) => r.id !== event.id) };
    }
    default:
      break;
  }

  if (state.taskId === null || event.taskId !== state.taskId) return state;

  switch (event.type) {
    case 'text-delta':
      return { ...state, streamingText: state.streamingText + event.delta };
    case 'plan':
      return { ...state, plan: event.steps };
    case 'tool': {
      const idx = state.tools.findLastIndex(
        (t) =>
          t.status === 'running' &&
          t.tool === event.tool &&
          t.action === event.action &&
          t.target === event.target,
      );
      const found = idx >= 0 ? state.tools[idx] : undefined;
      if (found) {
        const tools = state.tools.slice();
        tools[idx] = { ...found, status: event.status, message: event.message };
        return { ...state, tools };
      }
      const activity: ToolActivity = {
        key: state.nextToolKey,
        tool: event.tool,
        action: event.action,
        target: event.target,
        status: event.status,
        message: event.message,
      };
      return { ...state, tools: [...state.tools, activity], nextToolKey: state.nextToolKey + 1 };
    }
    case 'egress':
      return { ...state, egress: [...state.egress, event.entry] };
    case 'usage':
      return { ...state, steps: event.steps, costUsd: event.costUsd };
    case 'task-finished':
      return {
        ...state,
        status: event.status,
        finishMessage: event.message,
        confirmQueue: state.confirmQueue.filter((r) => r.taskId !== event.taskId),
      };
  }
}
