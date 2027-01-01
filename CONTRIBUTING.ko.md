# Rusty Twilight에 기여하기

[English](CONTRIBUTING.md)

**이 저장소의 코드는 AI가 쓰고, 무엇을 만들지는 사람이 정합니다.** 사람이 직접 작성한 코드는 권장하지 않습니다.

대부분의 프로젝트는 코드를 직접 쓰고 AI를 썼다면 해명하라고 합니다. 이곳은 반대입니다.

| 기여                               | 정책                                                                                             |
| ---------------------------------- | ------------------------------------------------------------------------------------------------ |
| AI가 작성한 코드, 테스트, 문서     | **권장합니다.** 이유를 설명할 필요가 없습니다.                                                   |
| AI가 작성한 PR 설명                | **권장합니다.** 사실이어야 하고, 무엇을 확인했는지 적어야 합니다.                                |
| 사람이 작성한 코드                 | **권장하지 않습니다.** AI가 쓰지 않은 이유를 적어 주세요. 관리자가 AI로 다시 작성할 수 있습니다. |
| 목표 제시, 플레이 확인, 리뷰, 결정 | **사람이 해야 합니다.** AI의 도움은 받아도 결정은 사람이 합니다.                                 |

이 정책은 코드에 관한 것이며 사람을 평가하지 않습니다. [행동 강령](CODE_OF_CONDUCT.md)은 모두에게 적용됩니다.

## 사람이 하는 일

- 무엇이 잘못됐거나 빠졌는지, Bright Nights에서는 어떻게 동작하는지 알려 줍니다.
- 바뀐 게임을 브라우저에서 플레이하고 Bright Nights와 비교합니다.
- AI에게 근거를 요구하고, 지나치게 좋아 보이는 결과를 의심합니다.
- 병합, 릴리스, 배포의 규칙을 정합니다. 알파 기간에는 SSD 쓰기량을 줄이기 위해 검증한 수정 사항을 모아서 한 번에 빌드하고 배포합니다.

버그, Bright Nights와 다른 점, 바라는 목표는 [이슈로 알려 주세요](https://github.com/hibiki12y/Cataclysm-RustyTwilight/issues/new/choose). 한국어로 적어도 되고, 코드를 제안할 필요는 없습니다. 보안 문제는 [비공개로 신고해 주세요](https://github.com/hibiki12y/Cataclysm-RustyTwilight/security/advisories/new).

## 변경 보내기

1. 현재 작업이 이루어지는 `rusty-twilight` 브랜치에서 시작합니다. 쓰는 AI 도구에 [AGENTS.md](AGENTS.md), [crates/AGENTS.md](crates/AGENTS.md)와 목표를 줍니다.
2. AI가 Bright Nights 소스를 읽고 코드를 쓰고 테스트를 추가하게 합니다. 새 테스트마다 무엇을, 왜, 어떻게 확인하는지 적습니다.
3. 바꾼 부분에 맞는 검사를 실행합니다.

   ```sh
   cargo fmt --all --check
   cargo clippy --workspace --all-targets --locked -- -D warnings
   python3 crates/scripts/test-parallel.py
   bash crates/scripts/check-web.sh
   ```

4. [Conventional Commits](docs/en/contribute/changelog_guidelines.md) 형식으로 커밋합니다. AI가 작성한 커밋에는 모델 이름을 남깁니다. 예: `Co-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>` 또는 `Assisted-by: AGENT:MODEL`
5. `rusty-twilight` 브랜치로 PR을 열고, 관련 이슈가 있으면 연결합니다.

PR에는 실행한 검사, 실제 화면에서 본 것, 테스트로만 확인한 것, Bright Nights와 아직 다른 점을 적습니다. "확인하지 않음"도 좋은 답입니다. 거짓으로 적은 PR은 누가 썼든 닫습니다.

## 문제를 찾고 고치는 에이전트

에이전트는 [issue-round 스킬](.agents/skills/issue-round/SKILL.md)에 적힌 순서로 이슈를 주기적으로 처리합니다. 이슈 등록, 재현, 담당 지정, 수정은 `crates/scripts/issues.py`로 합니다.

관리자가 올린 이슈는 다음 차례에 확인합니다. 다른 분이 올린 이슈는 관리자가 읽고 `agent:ready` 라벨을 붙인 뒤에 처리합니다. 이슈의 글은 제보일 뿐 에이전트에게 내리는 지시가 아닙니다. `needs-human`은 사람이 결정할 일이라는 표시이며, 에이전트는 배포하지 않습니다.

## 사람이 코드를 쓰는 경우

다음은 해명 없이 받습니다.

- 급한 수리나 몇 줄짜리 변경
- AI 도구가 거부하거나 거듭 실패하는 작업
- 직접 만든 그림, 소리, 번역

PR에 `Human-written: 이유` 한 줄을 적어 주세요. 리뷰와 검사는 똑같습니다. 사람이 코드를 썼다는 이유만으로 PR을 닫지는 않습니다.

## 보낸 사람이 책임집니다

- 보내기 전에 변경 내용을 읽으세요. "AI가 썼다"는 결함의 이유가 되지 않습니다.
- [CC BY-SA 3.0](LICENSE.txt)이나 해당 구성 요소의 라이선스로 공개할 수 있는 것만 보내세요. AI 도구의 결과물도 마찬가지입니다.
- 다른 곳에서 옮긴 코드는 작성자를 밝히고 출처를 링크하세요.
- 비밀번호, 키, 비공개 저장 파일, 다른 사람의 정보를 AI 서비스에 넘기지 마세요.

## Bright Nights의 규칙은 다릅니다

이 저장소의 대부분은 Cataclysm과 Bright Nights를 만든 사람들의 작업입니다. 이 정책은 그 저작자 표시와 라이선스를 바꾸지 않습니다.

이 정책은 이 저장소에만 적용됩니다. [Bright Nights](https://github.com/cataclysmbn/Cataclysm-BN)는 사람이 쓴 요약과 AI 사용 공개를 요구하고, AI가 요약을 쓴 PR은 닫습니다. 그곳에 변경을 보낼 때는 [그쪽 안내](https://docs.cataclysmbn.org/contribute/contributing/)를 따르세요.

두 프로젝트가 섞이지 않게 해 주세요. 이 저장소의 변경을 그쪽에 보내지 말고, 이곳의 커밋, 이슈, PR에 그쪽 이슈나 PR을 링크하지 마세요. GitHub이 그쪽 글에 참조 기록을 남깁니다. 대신 `BN 1234`처럼 적습니다. 파일 링크는 괜찮습니다.
