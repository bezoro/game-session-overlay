import type { AudioUndo, Channel, Playback, RestoredAudio } from "./desktop";

export function describeUndo(undo: AudioUndo, state: Playback | null) {
    const { previous, output, level } = undo;
    const name = (id: string) => state?.devices.find(d => d.id === id)?.name;
    const details = [];
    if (previous.game !== output || previous.media !== output) {
        if (previous.game === previous.media)
            details.push("Restore " + (name(previous.game) ?? "the previous output") + " for games and media.");
        else
            details.push("Restore " + (name(previous.game) ?? "the previous game output")
                + " for games and " + (name(previous.media) ?? "the previous media output") + " for media.");
    }
    if (level)
        details.push("Return " + (name(output) ?? "the current device") + " to "
            + Math.round(level.before * 100) + "%.");
    details.push("Later changes will be kept.");
    return details.join(" ");
}

// In the preview each virtual endpoint has its own volume and mute switch.
export function demoAudio() {
    const levels = new Map<string, Channel>();
    function select(state: Playback, id: string) {
        if (state.master) levels.set(state.master.id, { ...state.master });
        state.defaults = { game: id, media: id };
        state.master = levels.get(id) ?? {
            id, pid: 0, active: false, percent: 60, muted: false,
        };
        return state.master;
    }
    function apply(state: Playback, id: string, percent: number) {
        const previous = { ...state.defaults };
        const master = select(state, id);
        const level = master.percent === percent ? null
            : { before: master.percent / 100, applied: percent / 100 };
        master.percent = percent;
        const undo = level || previous.game !== id || previous.media !== id
            ? { previous, output: id, level } : null;
        return { undo, volumeConfirmed: true };
    }
    function undo(state: Playback, {output, previous, level}: AudioUndo): RestoredAudio {
        if (state.defaults.game !== output || state.defaults.media !== output ||
            state.master?.id !== output) return "keptOutputs";
        let result: RestoredAudio = "complete";
        if (level) {
            if (state.master.percent === Math.round(level.applied * 100))
                state.master.percent = Math.round(level.before * 100);
            else result = "keptVolume";
        }
        select(state, previous.game);
        state.defaults.media = previous.media;
        return result;
    }
    return { select, apply, undo };
}
