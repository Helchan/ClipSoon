/** Hand-drawn SVG icons used by the panel (ui-spec §7.3 / §8.2). */

export interface IconProps {
  size?: number;
  className?: string;
}

const iconProps = (size: number) => ({
  width: size,
  height: size,
  viewBox: "0 0 14 14",
  fill: "none" as const,
  stroke: "currentColor",
  strokeWidth: 1.45,
  strokeLinecap: "round" as const,
  strokeLinejoin: "round" as const,
  "aria-hidden": true,
  focusable: false,
});

/** 30×30 magnifier: circle bbox (4,3,18,18) + handle (19,19)→(26,26). */
export function SearchIcon({ className }: { className?: string }) {
  return (
    <svg
      viewBox="0 0 30 30"
      width="100%"
      height="100%"
      fill="none"
      className={className}
      aria-hidden="true"
      focusable="false"
    >
      <circle cx="13" cy="12" r="9" stroke="currentColor" strokeWidth="3" />
      <path
        d="M19 19 26 26"
        stroke="currentColor"
        strokeWidth="3"
        strokeLinecap="round"
      />
    </svg>
  );
}

/** Solid row / menu star. */
export function StarIcon({ size = 16, className }: IconProps) {
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 14 14"
      fill="currentColor"
      className={className}
      aria-hidden="true"
      focusable="false"
    >
      <path d="M7 1.4l1.7 3.45 3.8.55-2.75 2.68.65 3.78L7 10.08l-3.4 1.78.65-3.78L1.5 5.4l3.8-.55z" />
    </svg>
  );
}

/** 全选: rounded square with a check. */
export function CheckSquareIcon({ size = 14, className }: IconProps) {
  return (
    <svg {...iconProps(size)} className={className}>
      <rect x="2.7" y="2.7" width="8.6" height="8.6" rx="1" />
      <path d="M4.7 7.0 6.4 8.7 9.4 5.1" />
    </svg>
  );
}

/** 取消收藏: outlined star with a diagonal strike. */
export function UnfavoriteIcon({ size = 14, className }: IconProps) {
  return (
    <svg {...iconProps(size)} className={className}>
      <path d="M7 1.6l1.6 3.3 3.6.52-2.6 2.55.62 3.6L7 9.86l-3.22 1.7.62-3.6L1.8 5.42l3.6-.52z" />
      <path d="M2.6 2.6 11.4 11.4" />
    </svg>
  );
}

/** 删除: cross. */
export function DeleteIcon({ size = 14, className }: IconProps) {
  return (
    <svg {...iconProps(size)} className={className}>
      <path d="M3 3 11 11" />
      <path d="M11 3 3 11" />
    </svg>
  );
}

/** 清空: trash can. */
export function TrashIcon({ size = 14, className }: IconProps) {
  return (
    <svg {...iconProps(size)} className={className}>
      <path d="M2.5 4.5h9" />
      <path d="M5.3 3h3.4" />
      <rect x="3.7" y="4.5" width="6.6" height="7" rx="1.1" />
      <path d="M6 6.3v3.6" />
      <path d="M8 6.3v3.6" />
    </svg>
  );
}

/** 设置: gear (six teeth + outer/inner ring). */
export function GearIcon({ size = 14, className }: IconProps) {
  const angles = [0, 60, 120, 180, 240, 300];
  return (
    <svg {...iconProps(size)} className={className}>
      {angles.map((angle) => (
        <rect
          key={angle}
          x="5.9"
          y="0.6"
          width="2.2"
          height="2.9"
          rx="0.6"
          transform={`rotate(${angle} 7 7)`}
        />
      ))}
      <circle cx="7" cy="7" r="3.8" />
      <circle cx="7" cy="7" r="1.3" />
    </svg>
  );
}

/** Generic file sheet, used by the file list. */
export function FileGlyphIcon({ size = 16, className }: IconProps) {
  return (
    <svg {...iconProps(size)} className={className}>
      <path d="M3.2 1.7h5.1l2.9 2.9v7.7H3.2z" />
      <path d="M8.3 1.7v2.9h2.9" />
    </svg>
  );
}

/** Picture sheet, used by the file list for image paths. */
export function ImageGlyphIcon({ size = 16, className }: IconProps) {
  return (
    <svg {...iconProps(size)} className={className}>
      <rect x="1.8" y="2.6" width="10.4" height="8.8" rx="1.2" />
      <circle cx="5" cy="5.6" r="0.9" fill="currentColor" stroke="none" />
      <path d="M2.6 9.9l3-3 2 2 1.6-1.4 2.4 2.4" />
    </svg>
  );
}
