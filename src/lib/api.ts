import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { AGENT_EVENT, type CommandName, type Commands } from '../shared/commands';
import type { AgentEvent } from '../shared/types';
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
