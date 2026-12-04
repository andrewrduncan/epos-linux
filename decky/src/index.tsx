import {
  ButtonItem,
  DialogButton,
  Field,
  Focusable,
  PanelSection,
  PanelSectionRow,
  SliderField,
  ToggleField,
  staticClasses,
} from "@decky/ui";
import { callable, definePlugin, toaster } from "@decky/api";
import { useEffect, useRef, useState } from "react";
import { FaHeadphones } from "react-icons/fa";

type Settings = {
  preset: string;
  eq: number[];
  surround: boolean;
  reverb: number;
  sidetone: number | null;
  noise_reduction: boolean | null;
  voice_boost: number;
};
type State = {
  settings: Settings;
  presets: string[];
  bands: string[];
  status: {
    connected: boolean;
    device: string | null;
    engine_running: boolean;
    surround_running: boolean;
    game_volume: number | null;
  };
};

const getState = callable<[], State>("get_state");
const setValues = callable<[patch: Record<string, unknown>], State>("set_values");

/** Sends changes one call at a time; while a call is running, newer changes are merged
 *  and sent next, so dragging a slider never queues up dozens of calls. */
function useSender(onState: (s: State) => void) {
  const busy = useRef(false);
  const pending = useRef<Record<string, unknown> | null>(null);
  return async (patch: Record<string, unknown>) => {
    pending.current = { ...(pending.current ?? {}), ...patch };
    if (busy.current) return;
    busy.current = true;
    try {
      while (pending.current) {
        const p = pending.current;
        pending.current = null;
        const s = await setValues(p);
        if (!pending.current) onState(s);
      }
    } catch (e) {
      toaster.toast({ title: "EPOS Linux", body: String(e) });
    } finally {
      busy.current = false;
    }
  };
}

function Content() {
  const [st, setSt] = useState<State | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const send = useSender(setSt);

  useEffect(() => {
    getState().then(setSt).catch((e) => setErr(String(e)));
  }, []);

  if (err) {
    return (
      <PanelSection>
        <PanelSectionRow>
          <Field label="EPOS Linux unavailable" description={err} />
        </PanelSectionRow>
      </PanelSection>
    );
  }
  if (!st) {
    return (
      <PanelSection>
        <PanelSectionRow>
          <Field label="Loading…" />
        </PanelSectionRow>
      </PanelSection>
    );
  }

  const s = st.settings;
  const local = (patch: Partial<Settings>) => setSt({ ...st, settings: { ...s, ...patch } });

  return (
    <>
      <PanelSection>
        <PanelSectionRow>
          <Field
            label={st.status.connected ? st.status.device ?? "GSP 670 connected" : "Headset not found"}
            description={
              st.status.engine_running
                ? "EQ and virtual 7.1 active"
                : "Open the EPOS Linux app once to set up the audio engine"
            }
          />
        </PanelSectionRow>
      </PanelSection>

      <PanelSection title="Sound">
        {/* Preset buttons, not a dropdown: a dropdown opens a popup menu that can keep the
            game's input focus after it closes. */}
        <PanelSectionRow>
          <Field label="EQ preset" description={s.preset === "CUSTOM" ? "Custom (edited)" : s.preset} />
        </PanelSectionRow>
        <PanelSectionRow>
          <Focusable style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: "6px" }} flow-children="row">
            {st.presets.map((p) => (
              <DialogButton
                key={p}
                style={{
                  minWidth: 0,
                  padding: "6px 4px",
                  fontSize: "12px",
                  ...(p === s.preset ? { background: "#4fd1c1", color: "#0e1a1c" } : {}),
                }}
                onClick={() => {
                  local({ preset: p });
                  send({ preset: p });
                }}
              >
                {p}
              </DialogButton>
            ))}
          </Focusable>
        </PanelSectionRow>
        <PanelSectionRow>
          <ToggleField
            label="Virtual 7.1 surround"
            description="Set the game to 7.1 and relaunch it after switching"
            checked={s.surround}
            onChange={(v) => {
              local({ surround: v });
              send({ surround: v });
            }}
          />
        </PanelSectionRow>
        <PanelSectionRow>
          <SliderField
            label="Reverb"
            value={Math.round(s.reverb * 100)}
            min={0}
            max={100}
            step={5}
            showValue
            valueSuffix="%"
            disabled={!s.surround}
            onChange={(v) => {
              local({ reverb: v / 100 });
              send({ reverb: v / 100 });
            }}
          />
        </PanelSectionRow>
        <PanelSectionRow>
          <SliderField
            label="Game volume"
            value={Math.round((st.status.game_volume ?? 1) * 100)}
            min={0}
            max={100}
            step={5}
            showValue
            valueSuffix="%"
            onChange={(v) => {
              setSt({ ...st, status: { ...st.status, game_volume: v / 100 } });
              send({ game_volume: v / 100 });
            }}
          />
        </PanelSectionRow>
      </PanelSection>

      <PanelSection title="Equalizer">
        {st.bands.map((band, i) => (
          <PanelSectionRow key={band}>
            <SliderField
              label={`${band} Hz`}
              value={s.eq[i]}
              min={-12}
              max={12}
              step={0.5}
              showValue
              valueSuffix=" dB"
              resetValue={0}
              onChange={(v) => {
                const eq = [...s.eq];
                eq[i] = v;
                local({ eq, preset: "CUSTOM" });
                send({ eq });
              }}
            />
          </PanelSectionRow>
        ))}
        <PanelSectionRow>
          <ButtonItem
            layout="below"
            onClick={() => {
              local({ preset: "FLAT", eq: s.eq.map(() => 0) });
              send({ preset: "FLAT" });
            }}
          >
            Reset EQ to flat
          </ButtonItem>
        </PanelSectionRow>
      </PanelSection>

      <PanelSection title="Microphone">
        <PanelSectionRow>
          <SliderField
            label="Sidetone"
            description="Hear your own voice"
            value={s.sidetone ?? 0}
            min={0}
            max={10}
            step={1}
            showValue
            onChange={(v) => {
              local({ sidetone: v });
              send({ sidetone: v });
            }}
          />
        </PanelSectionRow>
        <PanelSectionRow>
          <ToggleField
            label="Noise reduction"
            description="AI noise suppression (RNNoise)"
            checked={!!s.noise_reduction}
            onChange={(v) => {
              local({ noise_reduction: v });
              send({ noise_reduction: v });
            }}
          />
        </PanelSectionRow>
        <PanelSectionRow>
          <SliderField
            label="Voice boost"
            description="Louder voice without clipping"
            value={s.voice_boost}
            min={0}
            max={18}
            step={1}
            showValue
            valueSuffix=" dB"
            onChange={(v) => {
              local({ voice_boost: v });
              send({ voice_boost: v });
            }}
          />
        </PanelSectionRow>
      </PanelSection>
    </>
  );
}

export default definePlugin(() => ({
  name: "EPOS Linux",
  titleView: <div className={staticClasses.Title}>EPOS Linux</div>,
  content: <Content />,
  icon: <FaHeadphones />,
}));
