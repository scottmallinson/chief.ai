import { useCallback, useRef, useState } from 'react';

import { askAgent, describeTool, type ChatMessage, type ChatTurn } from '@/lib/agent';

type Status = 'idle' | 'thinking';

export interface UseChat {
  messages: ChatMessage[];
  status: Status;
  /** The answer being written right now, before the model has finished. */
  partial: string;
  /** What the model is busy doing, when it is not writing. */
  activity: string | null;
  error: string | null;
  send: (content: string) => void;
  /** Give up on the answer being written, keeping what there is of it. */
  stop: () => void;
  /** Start again with nothing said. */
  clear: () => void;
}

/**
 * What the model is shown of the conversation.
 *
 * A question stopped before a word was written has no answer, and sending it
 * would have the model answer it now, along with the next one.
 */
function turnsOf(messages: ChatMessage[]): ChatTurn[] {
  return messages
    .filter((message, index) => {
      const said = message.role === 'user' ? messages[index + 1] : message;
      return !(said?.stopped === true && said.content === '');
    })
    .map(({ role, content }) => ({ role, content }));
}

/** Hold a conversation with the local model. */
export function useChat(): UseChat {
  const [messages, setMessages] = useState<ChatMessage[]>([]);
  const [status, setStatus] = useState<Status>('idle');
  const [partial, setPartial] = useState('');
  const [activity, setActivity] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const nextId = useRef(0);
  // The question in flight. Anything that arrives for another is ignored.
  const asking = useRef<AbortController | null>(null);

  const identify = useCallback((kind: string) => {
    nextId.current += 1;
    // The time as well, because the count starts again when the window reloads
    // and an answer to a question asked before that may still be arriving.
    return `${kind}-${Date.now()}-${nextId.current}`;
  }, []);

  const settle = useCallback(() => {
    asking.current = null;
    setPartial('');
    setActivity(null);
    setStatus('idle');
  }, []);

  const send = useCallback(
    (content: string) => {
      const question = content.trim();
      if (question === '' || status === 'thinking') return;

      const asked: ChatMessage = {
        id: identify('message'),
        role: 'user',
        content: question,
        at: new Date().toISOString(),
        provenance: null,
      };
      const transcript = [...messages, asked];

      setMessages(transcript);
      setStatus('thinking');
      setPartial('');
      setActivity(null);
      setError(null);

      const inFlight = new AbortController();
      asking.current = inFlight;

      askAgent(
        turnsOf(transcript),
        identify('request'),
        (update) => {
          if (asking.current !== inFlight) return;

          switch (update.kind) {
            case 'delta':
              setActivity(null);
              setPartial((written) => written + update.text);
              break;
            case 'restart':
              // What was written turned out to be preamble to a tool call.
              setPartial('');
              break;
            case 'tool':
              setPartial('');
              setActivity(describeTool(update.name));
              break;
            case 'waking':
              // Not a tool and not an answer: the model is being read back off
              // disk because nothing had needed it for a while. Saying so is
              // the difference between a slow answer and a broken one.
              setActivity('Starting the model on this machine');
              break;
          }
        },
        inFlight.signal,
      )
        .then((reply) => {
          if (asking.current !== inFlight) return;

          // Cleared in the same update as the finished message, so the answer
          // is never on screen twice.
          settle();
          setMessages((current) => [
            ...current,
            {
              id: identify('message'),
              role: 'assistant',
              content: reply.content,
              at: new Date().toISOString(),
              // Taken from the answer rather than inferred from the tool names
              // seen on the stream. The stream said which tools ran; it could
              // not say what rows were read, and once a read is a query rather
              // than a tool call it stopped being able to say anything at all.
              provenance: reply.provenance,
            },
          ]);
        })
        .catch((cause: unknown) => {
          if (asking.current !== inFlight) return;

          settle();
          setError(cause instanceof Error ? cause.message : String(cause));
        });
    },
    [identify, messages, settle, status],
  );

  const stop = useCallback(() => {
    if (asking.current === null) return;

    asking.current.abort();
    settle();
    setMessages((current) => [
      ...current,
      {
        id: identify('message'),
        role: 'assistant',
        content: partial,
        at: new Date().toISOString(),
        provenance: null,
        stopped: true,
      },
    ]);
  }, [identify, partial, settle]);

  const clear = useCallback(() => {
    asking.current?.abort();
    settle();
    setMessages([]);
    setError(null);
  }, [settle]);

  return { messages, status, partial, activity, error, send, stop, clear };
}
