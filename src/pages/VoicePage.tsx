import { useCallback, useEffect, useRef, useState } from "react";
import {
  AudioLines,
  CheckCircle2,
  CircleAlert,
  Download,
  Mic,
  MicOff,
  Radio,
  RefreshCw,
  ShieldCheck,
  Square,
  Volume2,
} from "lucide-react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import GlassCard from "../components/GlassCard";
import HudFrame from "../components/HudFrame";
import LogoMark from "../components/LogoMark";
import Button from "../components/ui/Button";
import Select from "../components/ui/Select";
import {
  DEFAULT_VOICE_SETTINGS,
  getVoiceSettings,
  setVoiceSettings,
  type VoicePreset,
  type VoiceSettings,
} from "../lib/settings";

interface AudioDevice {
  id: string;
  name: string;
  isDefault: boolean;
  active: boolean;
}

interface AudioDeviceList {
  inputs: AudioDevice[];
  outputs: AudioDevice[];
  vbCableInstalled: boolean;
}

interface AudioSettings {
  inputId: string;
  outputId: string;
  monitorEnabled: boolean;
  monitorOutputId: string;
  autoStart: boolean;
  denoiseEnabled: boolean;
  noiseGateEnabled: boolean;
  attenLimDb: number;
  postFilterBeta: number;
}

interface AudioEngineState {
  settings: AudioSettings;
  running: boolean;
  status: string;
  vbCableDownloadUrl: string;
}

interface VoiceLevel {
  inputDb: number;
  outputDb: number;
  cpuPercent: number;
  latencyMs: number;
}

interface EngineStatus {
  running: boolean;
  message: string;
}

const PRESETS: Array<{ value: VoicePreset; label: string }> = [
  { value: "natural", label: "Natural" },
  { value: "deep", label: "Deep" },
  { value: "bright", label: "Bright" },
  { value: "radio", label: "Radio" },
  { value: "robot", label: "Robot" },
];

const EMPTY_SETTINGS: AudioSettings = {
  inputId: "",
  outputId: "",
  monitorEnabled: false,
  monitorOutputId: "",
  autoStart: false,
  denoiseEnabled: true,
  noiseGateEnabled: true,
  attenLimDb: 30,
  postFilterBeta: 0.02,
};

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

function Toggle({
  checked,
  onChange,
  label,
  description,
}: {
  checked: boolean;
  onChange: (value: boolean) => void;
  label: string;
  description: string;
}) {
  return (
    <button
      type="button"
      role="switch"
      aria-checked={checked}
      onClick={() => onChange(!checked)}
      className="flex w-full items-center justify-between gap-4 rounded-[10px] border border-white/[0.07] bg-white/[0.025] px-4 py-3 text-left transition-colors hover:border-[color:var(--border-gold)]"
    >
      <span>
        <span className="block font-hud text-[13px] uppercase tracking-[0.12em] text-hud-text">
          {label}
        </span>
        <span className="mt-0.5 block text-[12px] text-hud-muted">{description}</span>
      </span>
      <span
        className={`relative h-6 w-11 shrink-0 rounded-full border transition-colors ${
          checked
            ? "border-[color:var(--accent-soft)]/70 bg-[color:var(--accent-soft)]/25"
            : "border-white/15 bg-white/[0.05]"
        }`}
      >
        <span
          className={`absolute top-[3px] h-4 w-4 rounded-full transition-transform ${
            checked
              ? "translate-x-[21px] bg-[color:var(--accent-soft)]"
              : "translate-x-[3px] bg-hud-muted"
          }`}
        />
      </span>
    </button>
  );
}

function LevelMeter({ label, levelDb }: { label: string; levelDb?: number }) {
  const ratio = levelDb === undefined ? 0 : Math.max(0, Math.min(1, (levelDb + 60) / 60));
  return (
    <div>
      <div className="mb-1.5 flex justify-between font-hud text-[10px] uppercase tracking-[0.16em] text-hud-muted">
        <span>{label}</span>
        <span>{levelDb === undefined ? "-- dB" : `${levelDb.toFixed(1)} dB`}</span>
      </div>
      <div className="h-2 overflow-hidden rounded-full bg-white/[0.07]">
        <div
          className="h-full rounded-full bg-[linear-gradient(90deg,#E5384F,#FFD479)] transition-[width] duration-100"
          style={{ width: `${ratio * 100}%` }}
        />
      </div>
    </div>
  );
}

export default function VoicePage() {
  const [settings, setSettings] = useState<AudioSettings>(EMPTY_SETTINGS);
  const [devices, setDevices] = useState<AudioDeviceList>({
    inputs: [],
    outputs: [],
    vbCableInstalled: false,
  });
  const [settingsReady, setSettingsReady] = useState(false);
  const [previewSettings, setPreviewSettings] = useState<VoiceSettings>(DEFAULT_VOICE_SETTINGS);
  const [previewSettingsReady, setPreviewSettingsReady] = useState(false);
  const [running, setRunning] = useState(false);
  const [busy, setBusy] = useState(false);
  const [status, setStatus] = useState("Loading audio devices...");
  const [error, setError] = useState("");
  const [level, setLevel] = useState<VoiceLevel>();
  const [playbackUrl, setPlaybackUrl] = useState<string>();
  const [recordingTest, setRecordingTest] = useState(false);
  const [testMessage, setTestMessage] = useState("");
  const recorderRef = useRef<MediaRecorder | undefined>(undefined);
  const testStreamRef = useRef<MediaStream | undefined>(undefined);
  const testContextRef = useRef<AudioContext | undefined>(undefined);
  const chunksRef = useRef<Blob[]>([]);
  const recordTimerRef = useRef<number | undefined>(undefined);
  const playbackUrlRef = useRef<string | undefined>(undefined);

  const refreshDevices = useCallback(async () => {
    try {
      const next = await invoke<AudioDeviceList>("list_audio_devices");
      setDevices(next);
      setError("");
    } catch (reason) {
      setError(`Could not list audio devices: ${errorText(reason)}`);
    }
  }, []);

  useEffect(() => {
    let active = true;
    void Promise.all([
      invoke<AudioDeviceList>("list_audio_devices"),
      invoke<AudioEngineState>("get_audio_engine_state"),
    ])
      .then(([deviceList, engineState]) => {
        if (!active) return;
        setDevices(deviceList);
        setSettings(engineState.settings);
        setRunning(engineState.running);
        setStatus(engineState.status);
      })
      .catch((reason: unknown) => {
        if (active) {
          setError(`Could not load voice settings: ${errorText(reason)}`);
          setStatus("Audio setup needs attention");
        }
      })
      .finally(() => {
        if (active) setSettingsReady(true);
      });
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    let active = true;
    void getVoiceSettings()
      .then((saved) => {
        if (active) setPreviewSettings(saved);
      })
      .catch((reason: unknown) => {
        if (active) setError(`Could not load voice preview settings: ${errorText(reason)}`);
      })
      .finally(() => {
        if (active) setPreviewSettingsReady(true);
      });
    return () => {
      active = false;
    };
  }, []);

  useEffect(() => {
    let cancelled = false;
    let unlisten: Array<() => void> = [];
    void Promise.all([
      listen<VoiceLevel>("voice-level", (event) => setLevel(event.payload)),
      listen<EngineStatus>("voice-engine-status", (event) => {
        setRunning(event.payload.running);
        setStatus(event.payload.message);
      }),
      listen<string>("voice-engine-error", (event) => setError(event.payload)),
    ])
      .then((unlisteners) => {
        if (cancelled) {
          unlisteners.forEach((remove) => remove());
        } else {
          unlisten = unlisteners;
        }
      })
      .catch((reason: unknown) => {
        if (!cancelled) {
          setError(`Could not subscribe to audio status: ${errorText(reason)}`);
        }
      });
    return () => {
      cancelled = true;
      unlisten.forEach((remove) => remove());
    };
  }, []);

  useEffect(() => {
    if (!settingsReady) return;
    const timer = window.setTimeout(() => {
      void invoke("set_params", {
        attenLimDb: settings.attenLimDb,
        postFilterBeta: settings.postFilterBeta,
        enabled: settings.denoiseEnabled,
      }).catch((reason: unknown) => setError(`Could not update denoiser: ${errorText(reason)}`));
    }, 140);
    return () => window.clearTimeout(timer);
  }, [settings.attenLimDb, settings.denoiseEnabled, settings.postFilterBeta, settingsReady]);

  useEffect(() => {
    if (!previewSettingsReady) return;
    void setVoiceSettings(previewSettings).catch((reason: unknown) =>
      setError(`Could not save voice preview settings: ${errorText(reason)}`),
    );
  }, [previewSettings, previewSettingsReady]);

  useEffect(() => {
    if (!settingsReady) return;
    void invoke("set_noise_gate", { enabled: settings.noiseGateEnabled }).catch(
      (reason: unknown) => setError(`Could not update noise gate: ${errorText(reason)}`),
    );
  }, [settings.noiseGateEnabled, settingsReady]);

  useEffect(() => {
    playbackUrlRef.current = playbackUrl;
  }, [playbackUrl]);

  useEffect(
    () => () => {
      if (recordTimerRef.current !== undefined) window.clearTimeout(recordTimerRef.current);
      if (recorderRef.current && recorderRef.current.state !== "inactive") {
        recorderRef.current.onstop = null;
        recorderRef.current.stop();
      }
      testStreamRef.current?.getTracks().forEach((track) => track.stop());
      if (testContextRef.current && testContextRef.current.state !== "closed") {
        void testContextRef.current.close();
      }
      if (playbackUrlRef.current) URL.revokeObjectURL(playbackUrlRef.current);
    },
    [],
  );

  const persistDevicePreferences = async (next: AudioSettings) => {
    setSettings(next);
    setError("");
    try {
      await invoke("set_audio_preferences", {
        inputId: next.inputId,
        outputId: next.outputId,
        monitorEnabled: next.monitorEnabled,
        monitorOutputId: next.monitorOutputId,
        autoStart: next.autoStart,
      });
    } catch (reason) {
      setError(`Could not save audio preferences: ${errorText(reason)}`);
      try {
        const state = await invoke<AudioEngineState>("get_audio_engine_state");
        setRunning(state.running);
        setStatus(state.status);
      } catch {
        // Keep the current state if the engine cannot report it.
      }
    }
  };

  const startEngine = async () => {
    setBusy(true);
    setError("");
    setStatus("Starting DeepFilterNet3...");
    try {
      await invoke("start_denoise", {
        inputId: settings.inputId,
        outputId: settings.outputId,
      });
      setRunning(true);
      setStatus("DeepFilterNet3 is processing your microphone.");
    } catch (reason) {
      setRunning(false);
      setStatus("Voice engine could not start");
      setError(errorText(reason));
    } finally {
      setBusy(false);
    }
  };

  const toggleLivePlayback = async () => {
    if (!running) return;
    setBusy(true);
    try {
      await persistDevicePreferences({ ...settings, monitorEnabled: !settings.monitorEnabled });
    } finally {
      setBusy(false);
    }
  };

  const stopEngine = async () => {
    setBusy(true);
    try {
      await invoke("stop_denoise");
      setRunning(false);
      setStatus("Voice denoising is stopped.");
    } catch (reason) {
      setError(`Could not stop voice engine: ${errorText(reason)}`);
    } finally {
      setBusy(false);
    }
  };

  const stopVoiceTest = () => {
    if (recordTimerRef.current !== undefined) {
      window.clearTimeout(recordTimerRef.current);
      recordTimerRef.current = undefined;
    }
    if (recorderRef.current && recorderRef.current.state !== "inactive") {
      recorderRef.current.stop();
    }
  };

  const startVoiceTest = async () => {
    if (!running) {
      setError("Start voice denoising first, then test the VB-CABLE Output signal.");
      return;
    }
    if (!navigator.mediaDevices?.getUserMedia || typeof MediaRecorder === "undefined") {
      setError("Voice recording is not supported in this WebView.");
      return;
    }
    setError("");
    setTestMessage("Looking for the VB-CABLE Output recording device...");
    try {
      let available = await navigator.mediaDevices.enumerateDevices();
      let cableDevice = available.find(
        (device) =>
          device.kind === "audioinput" && device.label.toLowerCase().includes("cable output"),
      );
      if (!cableDevice) {
        const permissionStream = await navigator.mediaDevices.getUserMedia({ audio: true });
        permissionStream.getTracks().forEach((track) => track.stop());
        available = await navigator.mediaDevices.enumerateDevices();
        cableDevice = available.find(
          (device) =>
            device.kind === "audioinput" && device.label.toLowerCase().includes("cable output"),
        );
      }
      if (!cableDevice) {
        throw new Error("VB-CABLE Output was not found. Install VB-Audio Cable and refresh devices.");
      }

      const stream = await navigator.mediaDevices.getUserMedia({
        audio: { deviceId: { exact: cableDevice.deviceId }, channelCount: 1 },
        video: false,
      });
      testStreamRef.current = stream;
      const context = new AudioContext({ latencyHint: "interactive", sampleRate: 48000 });
      testContextRef.current = context;
      await context.resume();
      const source = context.createMediaStreamSource(stream);
      const highPass = context.createBiquadFilter();
      highPass.type = "highpass";
      highPass.frequency.value =
        previewSettings.preset === "deep" ? 70 : previewSettings.preset === "bright" ? 110 : 85;
      const lowPass = context.createBiquadFilter();
      lowPass.type = "lowpass";
      lowPass.frequency.value = previewSettings.preset === "radio" ? 5200 : 15000;
      const compressor = context.createDynamicsCompressor();
      compressor.threshold.value = previewSettings.preset === "radio" ? -28 : -22;
      compressor.knee.value = 18;
      compressor.ratio.value = previewSettings.preset === "radio" ? 8 : 3.5;
      compressor.attack.value = 0.003;
      compressor.release.value = 0.18;
      const tone = context.createBiquadFilter();
      tone.type = "peaking";
      tone.frequency.value =
        previewSettings.preset === "deep"
          ? 180
          : previewSettings.preset === "bright"
            ? 3200
            : previewSettings.preset === "robot"
              ? 950
              : 1000;
      tone.gain.value =
        previewSettings.preset === "deep"
          ? 7
          : previewSettings.preset === "bright"
            ? 8
            : previewSettings.preset === "robot"
              ? 10
              : 2;
      tone.Q.value = previewSettings.preset === "robot" ? 3 : 0.9;
      const gain = context.createGain();
      gain.gain.value = previewSettings.voiceLevel / 80;
      const destination = context.createMediaStreamDestination();
      const limiter = context.createDynamicsCompressor();
      limiter.threshold.value = -2;
      limiter.knee.value = 0;
      limiter.ratio.value = 20;
      limiter.attack.value = 0.003;
      limiter.release.value = 0.12;
      source.connect(highPass);
      highPass.connect(lowPass);
      lowPass.connect(compressor);
      compressor.connect(tone);
      tone.connect(gain);
      gain.connect(limiter);
      limiter.connect(destination);
      const mimeType = MediaRecorder.isTypeSupported("audio/webm;codecs=opus")
        ? "audio/webm;codecs=opus"
        : undefined;
      const recorder = new MediaRecorder(destination.stream, mimeType ? { mimeType } : undefined);
      recorderRef.current = recorder;
      chunksRef.current = [];
      recorder.ondataavailable = (event) => {
        if (event.data.size > 0) chunksRef.current.push(event.data);
      };
      recorder.onstop = () => {
        destination.stream.getTracks().forEach((track) => track.stop());
        stream.getTracks().forEach((track) => track.stop());
        testStreamRef.current = undefined;
        testContextRef.current = undefined;
        if (context.state !== "closed") void context.close();
        setRecordingTest(false);
        const blob = new Blob(chunksRef.current, { type: recorder.mimeType || "audio/webm" });
        if (blob.size === 0) {
          setTestMessage("No audio was captured. Check that the selected microphone is reaching VB-CABLE.");
          return;
        }
        if (playbackUrlRef.current) URL.revokeObjectURL(playbackUrlRef.current);
        const url = URL.createObjectURL(blob);
        playbackUrlRef.current = url;
        setPlaybackUrl(url);
        setTestMessage("Test complete. Play back the processed virtual-microphone signal.");
      };
      recorder.onerror = () => {
        setError("The voice test recording failed.");
        destination.stream.getTracks().forEach((track) => track.stop());
        stream.getTracks().forEach((track) => track.stop());
        testStreamRef.current = undefined;
        testContextRef.current = undefined;
        if (context.state !== "closed") void context.close();
        setRecordingTest(false);
      };
      recorder.start();
      setRecordingTest(true);
      setTestMessage("Recording processed VB-CABLE Output for 5 seconds...");
      recordTimerRef.current = window.setTimeout(() => {
        recordTimerRef.current = undefined;
        if (recorder.state !== "inactive") recorder.stop();
      }, 5000);
    } catch (reason) {
      testStreamRef.current?.getTracks().forEach((track) => track.stop());
      testStreamRef.current = undefined;
      if (testContextRef.current && testContextRef.current.state !== "closed") {
        void testContextRef.current.close();
      }
      testContextRef.current = undefined;
      setTestMessage("");
      setError(`Could not test voice output: ${errorText(reason)}`);
    }
  };

  const updateSetting = <K extends keyof AudioSettings>(key: K, value: AudioSettings[K]) => {
    setSettings((current) => ({ ...current, [key]: value }));
  };

  const deviceLabel = (device: AudioDevice) =>
    `${device.name}${device.isDefault ? " · default" : ""}${device.active ? "" : " · not plugged in"}`;
  const selectedInput = devices.inputs.find((device) => device.id === settings.inputId);
  const selectedInputIsCableOutput =
    selectedInput !== undefined &&
    selectedInput.name.toLowerCase().includes("cable output") &&
    selectedInput.name.toLowerCase().includes("vb-audio");
  const inputOptions = [
    { value: "", label: "Windows default microphone" },
    ...devices.inputs.map((device) => ({
      value: device.id,
      label: deviceLabel(device),
    })),
  ];
  const outputOptions = [
    {
      value: "",
      label: devices.vbCableInstalled
        ? "VB-Audio Cable · recommended"
        : "VB-Audio Cable · not detected",
    },
    ...devices.outputs.map((device) => ({
      value: device.id,
      label: deviceLabel(device),
    })),
  ];
  const monitorOutputOptions = [
    { value: "", label: "Windows default playback device" },
    ...devices.outputs.map((device) => ({
      value: device.id,
      label: deviceLabel(device),
    })),
  ];

  return (
    <div className="mx-auto max-w-[1160px]">
      <div className="mb-5 flex items-end justify-between gap-4">
        <div>
          <div className="flex items-center gap-3">
            <LogoMark className="h-10 w-10 shrink-0" />
            <div>
              <p className="mb-1 font-hud text-[11px] uppercase tracking-[0.32em] text-[color:var(--accent-soft)]/70">
                SMOZ Audio Studio
              </p>
              <h1 className="font-display text-[24px] uppercase tracking-[0.12em] text-hud-text">
                Voice
              </h1>
              <p className="mt-1 text-[12px] text-hud-muted">
                DeepFilterNet3 noise reduction · Windows virtual microphone output
              </p>
            </div>
          </div>
        </div>
        <Button
          variant="ghost"
          size="sm"
          icon={<RefreshCw size={14} />}
          onClick={() => void refreshDevices()}
        >
          Refresh devices
        </Button>
      </div>

      {error && (
        <div
          role="alert"
          className="mb-4 flex items-start gap-2 rounded-[10px] border border-red-400/30 bg-red-400/[0.08] p-3 text-[12px] text-red-200"
        >
          <CircleAlert size={16} className="mt-0.5 shrink-0" />
          <span>{error}</span>
        </div>
      )}

      <div className="grid gap-4 lg:grid-cols-[minmax(0,1.35fr)_minmax(300px,0.65fr)]">
        <div className="space-y-4">
          <GlassCard className="overflow-hidden p-5">
            <div className="mb-5 flex items-center justify-between gap-4">
              <div className="flex items-center gap-3">
                <span
                  className={`grid h-10 w-10 place-items-center rounded-full border ${
                    running
                      ? "border-emerald-400/40 bg-emerald-400/10 text-emerald-300"
                      : "border-white/10 bg-white/[0.04] text-hud-muted"
                  }`}
                >
                  {running ? <Mic size={19} /> : <MicOff size={19} />}
                </span>
                <div>
                  <p className="font-hud text-[12px] uppercase tracking-[0.16em]">{status}</p>
                  <p className="mt-1 text-[11px] text-hud-muted">
                    {running
                      ? "Other apps can select CABLE Output as their microphone."
                      : "Audio processing runs only when you turn it on."}
                  </p>
                </div>
              </div>
              {running ? (
                <Button
                  variant="secondary"
                  size="sm"
                  icon={<Square size={13} />}
                  onClick={() => void stopEngine()}
                  disabled={busy}
                >
                  Stop
                </Button>
              ) : (
                <Button
                  size="sm"
                  icon={<AudioLines size={15} />}
                  onClick={() => void startEngine()}
                  disabled={busy || !settingsReady || (!settings.outputId && !devices.vbCableInstalled)}
                >
                  {busy ? "Starting..." : "Start denoising"}
                </Button>
              )}
            </div>

            <div className="grid gap-4 sm:grid-cols-2">
              <div>
                <p className="mb-1.5 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                  Microphone input
                </p>
                <Select
                  value={settings.inputId}
                  options={inputOptions}
                  onChange={(inputId) =>
                    void persistDevicePreferences({ ...settings, inputId })
                  }
                  label="Microphone input"
                  className="w-full"
                />
                {selectedInput && !selectedInput.active && (
                  <p className="mt-2 text-[10px] leading-4 text-amber-200/80">
                    This microphone is not plugged in. Enable it in Windows Sound settings or
                    start the app that provides it, then refresh devices.
                  </p>
                )}
                {selectedInputIsCableOutput && (
                  <p className="mt-2 text-[10px] leading-4 text-amber-200/80">
                    This is SMOZ's processed output, not a microphone. Selecting it creates a
                    feedback loop; choose your physical microphone instead.
                  </p>
                )}
              </div>
              <div>
                <p className="mb-1.5 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                  Render output
                </p>
                <Select
                  value={settings.outputId}
                  options={outputOptions}
                  onChange={(outputId) =>
                    void persistDevicePreferences({ ...settings, outputId })
                  }
                  label="Render output"
                  className="w-full"
                />
              </div>
            </div>

            <div className="mt-4 rounded-[10px] border border-white/[0.07] bg-black/15 p-3">
              <Toggle
                checked={settings.monitorEnabled}
                onChange={(monitorEnabled) =>
                  void persistDevicePreferences({ ...settings, monitorEnabled })
                }
                label="Headphone monitor"
                description="Also hear your processed microphone in your headphones"
              />
              {settings.monitorEnabled && (
                <div className="mt-3">
                  <p className="mb-1.5 font-hud text-[10px] uppercase tracking-[0.18em] text-hud-muted">
                    Monitor output
                  </p>
                  <Select
                    value={settings.monitorOutputId}
                    options={monitorOutputOptions}
                    onChange={(monitorOutputId) =>
                      void persistDevicePreferences({ ...settings, monitorOutputId })
                    }
                    label="Headphone monitor output"
                    className="w-full"
                  />
                  <p className="mt-2 text-[10px] leading-4 text-amber-200/80">
                    Use headphones to avoid microphone feedback. Keep this different from the
                    VB-CABLE render output.
                  </p>
                </div>
              )}
            </div>

            <div className="mt-5 grid gap-4 sm:grid-cols-2">
              <LevelMeter label="Input level" levelDb={level?.inputDb} />
              <LevelMeter label="Processed output" levelDb={level?.outputDb} />
            </div>
            <div className="mt-4 grid grid-cols-2 gap-3 rounded-[10px] border border-white/[0.07] bg-black/15 p-3">
              <div>
                <p className="font-hud text-[10px] uppercase tracking-[0.16em] text-hud-muted">
                  Estimated DSP latency
                </p>
                <p className="mt-1 font-display text-[18px] text-hud-text">
                  {level ? `${level.latencyMs.toFixed(0)} ms` : "--"}
                </p>
                <p className="mt-0.5 text-[10px] text-hud-muted">
                  Excludes Windows device buffering
                </p>
              </div>
              <div>
                <p className="font-hud text-[10px] uppercase tracking-[0.16em] text-hud-muted">
                  Measured DSP CPU
                </p>
                <p className="mt-1 font-display text-[18px] text-hud-text">
                  {level ? `${level.cpuPercent.toFixed(1)}%` : "--"}
                </p>
                <p className="mt-0.5 text-[10px] text-hud-muted">
                  Live processing-thread estimate
                </p>
              </div>
            </div>
          </GlassCard>

          <GlassCard className="p-5">
            <div className="mb-3 flex items-center gap-2">
              {devices.vbCableInstalled ? (
                <CheckCircle2 size={16} className="text-emerald-300" />
              ) : (
                <CircleAlert size={16} className="text-amber-300" />
              )}
              <p className="font-hud text-[12px] uppercase tracking-[0.19em]">
                VB-Audio Virtual Cable
              </p>
            </div>
            {devices.vbCableInstalled ? (
              <p className="text-[12px] leading-5 text-hud-muted">
                Detected. SMOZ sends processed audio to <strong>CABLE Input</strong>; Windows
                lists it on the Recording tab as <strong>CABLE Output</strong>. Choose that as the
                microphone in Discord, games, or other apps, or set it as the Windows default
                recording device to route every app through SMOZ.
              </p>
            ) : (
              <>
                <p className="text-[12px] leading-5 text-hud-muted">
                  Not detected. Install the driver from VB-Audio directly; SMOZ does not bundle or
                  silently install audio drivers.
                </p>
                <ol className="mt-3 list-decimal space-y-1 pl-5 text-[11px] leading-5 text-hud-muted">
                  <li>Download VB-CABLE from the official VB-Audio page.</li>
                  <li>Extract the archive and run the matching x64 setup as Administrator.</li>
                  <li>Install the driver, restart Windows, then refresh devices here.</li>
                  <li>Select CABLE Input here and CABLE Output as the mic in other apps.</li>
                </ol>
                <Button
                  className="mt-4"
                  size="sm"
                  variant="secondary"
                  icon={<Download size={14} />}
                  onClick={() =>
                    void invoke("open_vb_audio_download").catch((reason: unknown) =>
                      setError(`Could not open the VB-Audio page: ${errorText(reason)}`),
                    )
                  }
                >
                  Open official VB-Audio download
                </Button>
              </>
            )}
          </GlassCard>

          <GlassCard className="p-5">
            <div className="mb-3 flex items-center gap-2">
              <Radio size={16} className="text-[color:var(--accent-soft)]" />
              <p className="font-hud text-[12px] uppercase tracking-[0.19em]">Test virtual mic</p>
            </div>
            <p className="text-[11px] leading-5 text-hud-muted">
              Start live playback to hear your processed microphone in the selected headphones.
              You can also record five seconds from VB-CABLE Output to check what other apps
              receive. Voice-color presets affect only the recorded preview.
            </p>
            <div className="mt-3 grid grid-cols-5 gap-1.5">
              {PRESETS.map((preset) => (
                <button
                  key={preset.value}
                  type="button"
                  aria-pressed={previewSettings.preset === preset.value}
                  onClick={() =>
                    setPreviewSettings((current) => ({ ...current, preset: preset.value }))
                  }
                  className={`rounded-[8px] border px-2 py-2 font-hud text-[9px] uppercase tracking-[0.08em] transition-colors ${
                    previewSettings.preset === preset.value
                      ? "border-[color:var(--accent-soft)]/55 bg-[color:var(--accent-soft)]/10 text-hud-text"
                      : "border-white/[0.07] bg-white/[0.025] text-hud-muted hover:border-[color:var(--border-gold)]"
                  }`}
                >
                  {preset.label}
                </button>
              ))}
            </div>
            <label className="mt-4 block">
              <span className="mb-2 flex justify-between font-hud text-[10px] uppercase tracking-[0.14em] text-hud-muted">
                <span>Preview voice gain</span>
                <span>{previewSettings.voiceLevel}%</span>
              </span>
              <input
                type="range"
                min={50}
                max={160}
                step={1}
                value={previewSettings.voiceLevel}
                onChange={(event) =>
                  setPreviewSettings((current) => ({
                    ...current,
                    voiceLevel: Number(event.target.value),
                  }))
                }
                className="h-2 w-full cursor-pointer accent-[color:var(--accent-soft)]"
              />
            </label>
            <div className="mt-3 flex flex-wrap items-center gap-3">
              <Button
                size="sm"
                variant={settings.monitorEnabled ? "ghost" : "secondary"}
                icon={settings.monitorEnabled ? <Square size={13} /> : <Volume2 size={14} />}
                onClick={() => void toggleLivePlayback()}
                disabled={!running || busy || recordingTest}
              >
                {settings.monitorEnabled ? "Stop live playback" : "Test playback in real time"}
              </Button>
              <Button
                size="sm"
                variant={recordingTest ? "ghost" : "secondary"}
                icon={recordingTest ? <Square size={13} /> : <Mic size={14} />}
                onClick={recordingTest ? stopVoiceTest : () => void startVoiceTest()}
                disabled={!running || busy}
              >
                {recordingTest ? "Stop test" : "Record 5-second test"}
              </Button>
              {testMessage && <span className="text-[11px] text-hud-muted">{testMessage}</span>}
            </div>
            {playbackUrl && (
              <div className="mt-4 rounded-[10px] border border-[color:var(--accent-soft)]/20 bg-[color:var(--accent-soft)]/[0.05] p-3">
                <div className="mb-2 flex items-center gap-2 font-hud text-[11px] uppercase tracking-[0.16em] text-[color:var(--accent-soft)]">
                  <Volume2 size={13} /> Processed output playback
                </div>
                <audio controls className="w-full" src={playbackUrl} />
              </div>
            )}
          </GlassCard>
        </div>

        <div className="space-y-4">
          <HudFrame label="Signal processing" scan>
            <div className="space-y-2">
              <Toggle
                checked={settings.denoiseEnabled}
                onChange={(denoiseEnabled) => updateSetting("denoiseEnabled", denoiseEnabled)}
                label="DeepFilterNet3"
                description="Neural noise suppression at 48 kHz"
              />
              <Toggle
                checked={settings.noiseGateEnabled}
                onChange={(noiseGateEnabled) => updateSetting("noiseGateEnabled", noiseGateEnabled)}
                label="Noise gate"
                description="Smoothly reduces residual noise between words"
              />
              <Toggle
                checked={settings.autoStart}
                onChange={(autoStart) =>
                  void persistDevicePreferences({ ...settings, autoStart })
                }
                label="Auto-start denoising"
                description="Start the audio engine when SMOZ opens"
              />
            </div>
          </HudFrame>

          <HudFrame label="Denoiser tuning">
            <label className="block">
              <span className="mb-2 flex justify-between font-hud text-[11px] uppercase tracking-[0.14em] text-hud-muted">
                <span>Attenuation limit</span>
                <span>{settings.attenLimDb} dB</span>
              </span>
              <input
                type="range"
                min={0}
                max={100}
                step={1}
                value={settings.attenLimDb}
                onChange={(event) => updateSetting("attenLimDb", Number(event.target.value))}
                className="h-2 w-full cursor-pointer accent-[color:var(--accent-soft)]"
              />
              <span className="mt-1 block text-[10px] leading-4 text-hud-muted">
                Higher values allow stronger noise reduction; 100 dB means no attenuation cap.
              </span>
            </label>
            <label className="mt-5 block">
              <span className="mb-2 flex justify-between font-hud text-[11px] uppercase tracking-[0.14em] text-hud-muted">
                <span>Post-filter beta</span>
                <span>{settings.postFilterBeta.toFixed(3)}</span>
              </span>
              <input
                type="range"
                min={0}
                max={0.1}
                step={0.001}
                value={settings.postFilterBeta}
                onChange={(event) => updateSetting("postFilterBeta", Number(event.target.value))}
                className="h-2 w-full cursor-pointer accent-[color:var(--accent-soft)]"
              />
              <span className="mt-1 block text-[10px] leading-4 text-hud-muted">
                Applied live without restarting the microphone stream.
              </span>
            </label>
            <div className="mt-5 flex items-start gap-2 rounded-[9px] border border-white/[0.06] bg-white/[0.025] p-3 text-[10px] leading-4 text-hud-muted">
              <ShieldCheck size={14} className="mt-0.5 shrink-0 text-[color:var(--accent-soft)]" />
              80 Hz high-pass, automatic gain control, soft limiting, and the optional smooth gate
              run on the DSP worker.
            </div>
          </HudFrame>

          <GlassCard className="p-4">
            <p className="font-hud text-[11px] uppercase tracking-[0.16em] text-[color:var(--accent-soft)]">
              Audio routing
            </p>
            <p className="mt-2 text-[11px] leading-5 text-hud-muted">
              Choose the SMOZ output device as <strong>CABLE Input</strong>. In each chat or game
              app, choose <strong>CABLE Output</strong> for its microphone. Your physical mic stays
              selected as SMOZ’s input. DeepFilterNet suppresses background noise but is not
              acoustic echo cancellation; use headphones to prevent speaker audio from re-entering
              the microphone.
            </p>
          </GlassCard>
        </div>
      </div>
    </div>
  );
}
