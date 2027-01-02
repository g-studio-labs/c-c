import { onComms } from "@/lib/core/comms";
import { mirrorChannel, mirrorChannelLists } from "@/store/chat.store";
import { mirrorDirect, useDMStore } from "@/store/dm.store";
// These listen on their own; they have to be there when the core speaks.
import "@/store/agent-requests.store";
import "@/store/inbox.store";
import "@/store/posts.store";

/** The pieces that channels and private conversations share. */
onComms("thread", (thread) => {
  mirrorChannel(thread);
  mirrorDirect(thread);
});
onComms("lists", (lists) => {
  mirrorChannelLists(lists);
  if (lists.conversations) useDMStore.setState({ conversations: lists.conversations });
});
