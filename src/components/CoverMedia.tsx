import { isVideoPath } from "../lib/format";

interface CoverMediaProps {
  src: string;
  className?: string;
}

export default function CoverMedia({ src, className }: CoverMediaProps) {
  if (isVideoPath(src)) {
    return (
      <video
        src={src}
        className={className}
        autoPlay
        muted
        loop
        playsInline
        preload="metadata"
      />
    );
  }

  return <img src={src} alt="" className={className} draggable={false} />;
}
