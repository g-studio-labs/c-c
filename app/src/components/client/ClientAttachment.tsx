import { useEffect, useState } from "react";
import { Paperclip } from "lucide-react";

import { fetchClientFile } from "@/lib/client-portal";
import type { ClientImage } from "@/types/client";

export default function ClientAttachment({
  spaceId,
  itemId,
  file,
}: {
  spaceId: string;
  itemId: string;
  file: ClientImage;
}) {
  const [url, setUrl] = useState<string | null>(null);

  useEffect(() => {
    let made: string | null = null;
    let gone = false;
    fetchClientFile(spaceId, itemId, file.id)
      .then((blob) => {
        if (gone) return;
        made = URL.createObjectURL(blob);
        setUrl(made);
      })
      .catch(() => {});
    return () => {
      gone = true;
      if (made) URL.revokeObjectURL(made);
    };
  }, [spaceId, itemId, file.id]);

  const image = file.contentType.startsWith("image/");
  return (
    <a
      href={url ?? undefined}
      download={file.fileName}
      className="inline-flex max-w-full items-center gap-1.5 rounded-md border bg-muted/30 p-1.5 text-xs"
    >
      {image && url ? (
        <img src={url} alt={file.fileName} className="max-h-40 rounded" />
      ) : (
        <>
          <Paperclip className="size-3.5 shrink-0" />
          <span className="truncate">{file.fileName}</span>
        </>
      )}
    </a>
  );
}
