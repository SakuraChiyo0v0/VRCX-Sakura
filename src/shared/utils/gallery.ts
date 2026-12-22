type EmojiFrameLayout = {
    frameCount: number;
    framesPerLine: number;
    frameSize: number;
};

function getEmojiFrameLayout(frameCount: number): EmojiFrameLayout {
    const normalizedFrameCount = Math.min(
        64,
        Math.max(1, Number.isFinite(frameCount) ? Math.trunc(frameCount) : 1)
    );
    let framesPerLine = 2;
    if (normalizedFrameCount > 4) framesPerLine = 4;
    if (normalizedFrameCount > 16) framesPerLine = 8;
    const frameSize = 1024 / framesPerLine;
    return {
        frameCount: normalizedFrameCount,
        framesPerLine,
        frameSize
    };
}

function getEmojiAnimationName(frameCount: number, pingPong = false) {
    return `animated-emoji-${getEmojiFrameLayout(frameCount).frameCount}${pingPong ? '-bounce' : ''}`;
}

function buildEmojiKeyframes(frameCount: number, pingPong = false) {
    const { frameCount: count, framesPerLine: grid } =
        getEmojiFrameLayout(frameCount);
    const length = pingPong && count > 1 ? count * 2 - 2 : count;
    const rules = [];
    for (let i = 0; i <= length; i++) {
        const frame = i < count ? i : length - i;
        const x = (-100 * (frame % grid)) / grid;
        const y = (-100 * Math.floor(frame / grid)) / grid;
        rules.push(`${(100 * i) / length}%{transform:translate(${x}%,${y}%)}`);
    }
    return rules.join('');
}

export { getEmojiFrameLayout, getEmojiAnimationName, buildEmojiKeyframes };
