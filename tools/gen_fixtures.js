// 元の Electron 版のコマンド生成器から、Rust 版の比較テスト用の期待値を作る。
// 元の Electron 版のソースを、このフォルダの隣の sourcecode_v1 に置いたときだけ使える (公開のソースには含まれない)。
// 使い方: node tools/gen_fixtures.js > tests/fixtures/ffmpeg_args.json
const path = require('path');
const { generateFfmpegArgs, generateVideoCreationArgs } = require(
  path.join(__dirname, '..', '..', 'sourcecode_v1', 'src', 'utils', 'ffmpeg-command-generator.js')
);

// 身内向けのサーバーは公開のソースに入れないので、期待値にも入れない
const servers = ['TopazChat', 'VRCDN', 'Nyan01', 'Nyan02', 'YouTube', 'Twitch', 'Custom'];
const customUrls = ['rtmp://example.net', 'rtmp://example.net/', 'rtsp://example.com:8554/live', 'rtsp://example.com/live/', ''];
const qualities = ['PCM', 'AAC_HIGH', 'AAC_NORMAL'];
const cases = [];
for (const serverPreset of servers) {
  for (const customServerUrl of serverPreset === 'Custom' ? customUrls : ['']) {
    for (const audioQuality of qualities) {
      for (const useVideo of [false, true]) {
        for (const isFallback of [false, true]) {
          for (const hasFdkAac of [false, true]) {
            const input = {
              serverPreset, customServerUrl, streamKey: 'StreamKey', audioDevice: 'マイク (Realtek(R) Audio)',
              audioQuality, useVideo, isFallback, hasFdkAac, videoFilePath: 'C:\\data\\video.mp4',
            };
            cases.push({ input, args: generateFfmpegArgs(input) });
          }
        }
      }
    }
  }
}
const video = { image: 'C:\\画像\\image.png', output: 'C:\\data\\video.mp4' };
console.log(JSON.stringify({ cases, video: { ...video, args: generateVideoCreationArgs(video.image, video.output) } }, null, 1));
