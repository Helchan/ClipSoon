/** In-app confirmation dialog (ui-spec §9 / §11 visuals, §12.4 copy). */

import { useRef } from "react";
import type { ConfirmState } from "./usePanel";

interface ConfirmDialogProps {
  state: ConfirmState;
  onConfirm: () => void;
  onCancel: () => void;
}

export function ConfirmDialog({
  state,
  onConfirm,
  onCancel,
}: ConfirmDialogProps) {
  const cancelRef = useRef<HTMLButtonElement>(null);
  const confirmRef = useRef<HTMLButtonElement>(null);

  return (
    <div
      className="panel-modal"
      onMouseDown={(event) => {
        if (event.target === event.currentTarget) {
          onCancel();
        }
      }}
    >
      <div
        className="confirm-card"
        role="dialog"
        aria-modal="true"
        aria-labelledby="panel-confirm-title"
        onKeyDown={(event) => {
          if (event.key !== "Tab") {
            return;
          }
          event.preventDefault();
          const next =
            document.activeElement === cancelRef.current
              ? confirmRef.current
              : cancelRef.current;
          next?.focus();
        }}
      >
        <div id="panel-confirm-title" className="confirm-title">
          {state.title}
        </div>
        <div className="confirm-body">{state.body}</div>
        <div className="confirm-actions">
          <button
            ref={cancelRef}
            type="button"
            className="confirm-button"
            autoFocus
            onClick={onCancel}
          >
            {state.cancelLabel}
          </button>
          <button
            ref={confirmRef}
            type="button"
            className={`confirm-button${state.danger ? " is-danger" : ""}`}
            onClick={onConfirm}
          >
            {state.confirmLabel}
          </button>
        </div>
      </div>
    </div>
  );
}
