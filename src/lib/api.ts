import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import {
  AGENT_EVENT,
  VOICE_PROGRESS_EVENT,
  UPDATE_PROGRESS_EVENT,
  VOICE_TOGGLE_EVENT,
  type CommandName,
  type Commands,
} from '../shared/commands';
import type { AgentEvent, UpdateProgress, VoiceProgress } from '../shared/types';
import { errorMessage } from './errors';

export { errorMessage };

type ArgsOf<C extends CommandName> = Commands[C]['args'] extends Record<string, never>
  ? []
  : [args: Commands[C]['args']];

/** Typed invoke. Rejects with an Error whose message is Spanish. */
export async function call<C extends CommandName>(
  name: C,
  ...args: ArgsOf<C>
): Promise<Commands[C]['result']> {
  try {
    return (await invoke<Commands[C]['result']>(name, args[0] ?? {})) as Commands[C]['result'];
  } catch (e) {
    throw new Error(errorMessage(e));
  }
}

/** Subscribes to agent events. Resolves to the unlisten function. */
export async function onAgentEvent(listener: (event: AgentEvent) => void): Promise<() => void> {
  try {
    return await listen<AgentEvent>(AGENT_EVENT, (e) => listener(e.payload));
  } catch (e) {
    throw new Error(errorMessage(e));
  }
}

/** Download progress of the voice model. Resolves to the unlisten function. */
export async function onVoiceProgress(listener: (p: VoiceProgress) => void): Promise<() => void> {
  try {
    return await listen<VoiceProgress>(VOICE_PROGRESS_EVENT, (e) => listener(e.payload));
  } catch (e) {
    throw new Error(errorMessage(e));
  }
}

/** The voice shortcut was pressed. Resolves to the unlisten function. */
export async function onVoiceToggle(listener: () => void): Promise<() => void> {
  try {
    return await listen(VOICE_TOGGLE_EVENT, () => listener());
  } catch (e) {
    throw new Error(errorMessage(e));
  }
}

/** Install progress of an update. Resolves to the unlisten function. */
export async function onUpdateProgress(listener: (p: UpdateProgress) => void): Promise<() => void> {
  try {
    return await listen<UpdateProgress>(UPDATE_PROGRESS_EVENT, (e) => listener(e.payload));
  } catch (e) {
    throw new Error(errorMessage(e));
  }
}
