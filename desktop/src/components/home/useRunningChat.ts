import { useRef, useState } from "react";

/** Connect a chat client's clicks after one more on the server `id`. The count goes on from the
 *  previous server's, so a new server's first click is a count Fit check has not shown yet; only
 *  the server `id` the clicks are for decides whether its details are in Fit check. */
export function chatClicked(c: { id: number; clicks: number } | null, id: number): { id: number; clicks: number } {
  return { id, clicks: (c?.clicks ?? 0) + 1 };
}

/** Connect a chat client's clicks for the server `serverId`: a new server's details are not in Fit
 *  check until its first click. `chatSeen`: the click count Fit check last showed, across the card's
 *  remounts. */
export function useRunningChat(serverId: number) {
  const [chat, setChat] = useState<{ id: number; clicks: number } | null>(null);
  const chatSeen = useRef(0);
  return {
    chatShown: chat?.id === serverId ? chat.clicks : 0,
    chatSeen,
    onChat: () => setChat((c) => chatClicked(c, serverId)),
  };
}
