import { useEffect, useState } from "react";
import type { Alerts, PostBannerClient } from "./port";

/** How often the counts are re-read; unhanded > 60 s is time-driven, so no event signals it. */
export const REFRESH_MS = 15_000;

export interface PostBannerProps {
  client: PostBannerClient;
}

/** The banners in order: unhanded > 60 s, SEND_UNKNOWN, HELD; a count of 0 shows none. */
function banners(a: Alerts): string[] {
  const out: string[] = [];
  if (a.unhanded_60s > 0) out.push(`${a.unhanded_60s} booking posts not handed to WhatsApp for over 60 s`);
  if (a.send_unknown > 0) out.push(`${a.send_unknown} booking posts in SEND_UNKNOWN: check the LKS group`);
  if (a.held > 0) out.push(`${a.held} booking posts held (oldest ${a.oldest_age_s} s)`);
  return out;
}

export function PostBanner({ client }: PostBannerProps) {
  const [alerts, setAlerts] = useState<Alerts | null>(null);

  useEffect(() => {
    let live = true;
    async function read() {
      let answer;
      try {
        answer = await client.alerts();
      } catch {
        return;
      }
      // A failed read keeps the last counts on screen until the next read.
      if (live && "data" in answer) setAlerts(answer.data);
    }
    void read();
    const timer = setInterval(() => void read(), REFRESH_MS);
    const stop = client.onEvent(() => void read());
    return () => {
      live = false;
      clearInterval(timer);
      stop();
    };
  }, [client]);

  if (alerts === null) return null;
  return (
    <>
      {banners(alerts).map((text) => (
        <div className="notice" role="status" key={text}>
          <strong>{text}</strong>
        </div>
      ))}
    </>
  );
}
