import { Component } from "react";
import type { ReactNode, ErrorInfo } from "react";
import { api } from "../lib/api";
import { screenCrash } from "../lib/screenCrash";
import { Button } from "./page/Page";
import { ReportProblem } from "./ReportProblem";
import { EarlyScreenChrome } from "./TitleBar";

interface Props {
  children: ReactNode;
}

interface State {
  hasError: boolean;
  reporting: boolean;
}

export class ErrorBoundary extends Component<Props, State> {
  constructor(props: Props) {
    super(props);
    this.state = { hasError: false, reporting: false };
  }

  static getDerivedStateFromError(): Partial<State> {
    return { hasError: true };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("zWork render error:", error, info.componentStack);
    // Into the error reports, so a crash screen doesn't go unseen.
    api.reportScreenCrash(screenCrash(error, info.componentStack)).catch(() => {});
  }

  render() {
    if (this.state.hasError) {
      return (
        <div className="relative flex h-screen w-screen flex-col items-center justify-center overflow-hidden bg-paper px-8 text-center">
          <EarlyScreenChrome />
          <h2 className="text-[18px] font-semibold text-ink">Something went wrong</h2>
          <p className="mt-2 max-w-[400px] text-[13.5px] leading-relaxed text-ink-muted">
            zWork couldn't show this page. Your chats are still there. If it keeps happening, tell the zWork team what you were doing.
          </p>
          <div className="mt-5 flex gap-2">
            <Button onClick={() => this.setState({ reporting: true })}>Report a problem</Button>
            <Button variant="primary" onClick={() => this.setState({ hasError: false, reporting: false })}>Try again</Button>
          </div>
          {this.state.reporting && <ReportProblem where="crash" onClose={() => this.setState({ reporting: false })} />}
        </div>
      );
    }
    return this.props.children;
  }
}
