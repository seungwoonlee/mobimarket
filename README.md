<p align="center"><img src="docs/images/hero.png" width="920" alt="MobiMarket. 마비노기 모바일 거래소 시세와 제작 계산기. 살까, 만들까, 지금 팔까. 거래소 시세를 모아 대신 계산해 줍니다."></p>

<p align="center">
  <a href="https://github.com/seungwoonlee/mobimarket/releases/latest/download/mobi_market.exe"><img src="docs/images/download.png" width="270" alt="실행 파일 받기 (Windows)"></a><br>
  <sub>설치 없이 파일 하나로 켭니다 · <a href="https://github.com/seungwoonlee/mobimarket/releases/latest">최신 버전 안내</a></sub>
</p>

<p align="center">
  <a href="#한눈에-보기">한눈에 보기</a> &nbsp;·&nbsp;
  <a href="#게임-설정">게임 설정</a> &nbsp;·&nbsp;
  <a href="#받아서-켜기">받아서 켜기</a> &nbsp;·&nbsp;
  <a href="#화면-보는-법">화면 보는 법</a> &nbsp;·&nbsp;
  <a href="#안-될-때">안 될 때</a> &nbsp;·&nbsp;
  <a href="#알아-둘-것">알아 둘 것</a> &nbsp;·&nbsp;
  <a href="#개발자-안내">개발자 안내</a>
</p>

---

## 한눈에 보기

<table>
  <tr>
    <td width="25%" valign="top"><img src="docs/images/icon-tag.png" width="40" alt=""><br><b>시세를 봅니다</b><br>지금 최저가와 기간 최저·최고가, 매물수량을 한 줄에 보여 줍니다.</td>
    <td width="25%" valign="top"><img src="docs/images/icon-hammer.png" width="40" alt=""><br><b>만들지 정합니다</b><br>사는 값과 만드는 값을 비교해 싼 쪽을 알려 줍니다.</td>
    <td width="25%" valign="top"><img src="docs/images/icon-star.png" width="40" alt=""><br><b>장비를 찜합니다</b><br>찜한 장비를 모두 사면 얼마인지 더해 줍니다.</td>
    <td width="25%" valign="top"><img src="docs/images/icon-coin.png" width="40" alt=""><br><b>데카를 법니다</b><br>어떤 재료를 가공해 팔면 남는지 순서대로 보여 줍니다.</td>
  </tr>
</table>

**준비물:** 마비노기 모바일이 깔린 Windows 10 또는 11 PC(64비트). 그것뿐입니다.

## 게임 설정

MobiMarket은 게임의 **마비노기 모바일 AI 커넥터**로 거래소 시세를 읽습니다. 이것이 꺼져 있으면 시세를 새로 가져올 수 없습니다.

1. PC에서 마비노기 모바일에 접속하고 **환경설정 → 게임**으로 들어갑니다.
2. **AI 제어**에 있는 **마비노기 모바일 AI 커넥터**를 켭니다.

> [!NOTE]
> 일주일 동안 쓰지 않으면 저절로 꺼집니다. 오랜만에 켰는데 시세가 그대로라면 이 설정부터 확인해 주세요.

## 받아서 켜기

1. **파일을 받습니다.** 위의 노란 단추를 누르면 `mobi_market.exe`를 받습니다.
2. **새 폴더에 넣습니다.** 시세 기록이 실행 파일 옆에 `mobi_market.db`로 저장됩니다. 옮길 때는 두 파일을 함께 옮겨 주세요.
3. **두 번 눌러 켭니다.** 위쪽에 **CLI 연동됨**이 보이면 준비가 끝난 것입니다.

> [!TIP]
> 처음 보는 프로그램이라는 파란 경고가 나올 수 있습니다. 이 저장소에서 받은 파일이 맞을 때만 **추가 정보 → 실행**을 누르세요.

처음 켜면 배포할 때까지 모은 시세가 이미 들어 있습니다. 새 버전이 나오면 `mobi_market.exe`만 바꿔 넣으면 됩니다. 이름이 같으면 기록과 찜이 그대로 이어집니다.

## 화면 보는 법

### <img src="docs/images/icon-tag.png" width="24" alt=""> 주요 아이템 시세

<img src="docs/images/market.png" alt="시세 탭. 위에는 MOSPI 지수와 급등·급락 전광판, 왼쪽에는 품목 목록, 오른쪽에는 시세 그래프와 호가 상세가 있다.">

| 보이는 것 | 뜻 |
|---|---|
| **MOSPI** | 주요 품목 시세를 하나로 묶은 지수입니다. 100보다 크면 기간 시작보다 오른 것입니다. |
| **급등 · 급락** | 기간 동안 많이 오르고 내린 품목이 전광판처럼 흐릅니다. |
| **매물수량** | 가장 싼 3단계 가격에 나와 있는 개수입니다. 전체 매물이나 거래량이 아닙니다. |
| **호가 상세** | 품목을 누르면 가격대별로 몇 개가 나와 있는지 바로 보여 줍니다. |

시세는 30분마다 저절로 가져옵니다. 위쪽 **주기**에서 바꿀 수 있고, **최저가 지금 수집**을 누르면 바로 가져옵니다. **서버 시세 받기**를 누르면 공유된 시세와 매물수량을 받아 내 기록에 합칩니다.

### <img src="docs/images/icon-hammer.png" width="24" alt=""> 제작 아이템 계산기

<img src="docs/images/craft.png" alt="제작 계산기 탭. 완제품 가격, 재료를 모두 사는 값, 부족한 재료만 사는 값을 나란히 비교한다.">

장비를 고르면 완제품 가격과 제작비를 나란히 놓고 어느 쪽이 싼지 알려 줍니다. 가방과 창고에 있는 재료는 빼고 계산하며, 성공률도 함께 따집니다.

### <img src="docs/images/icon-star.png" width="24" alt=""> 내 찜 & 스펙업 견적

<img src="docs/images/favorites.png" alt="찜 탭. 찜한 장비의 총 견적과 품목별 현재가, 최근 7일 가격 범위, 시세 상태를 보여 준다.">

목록에서 별을 누르면 여기에 모입니다. 모두 사는 데 드는 값과, 지금이 최근 7일 중 싼 때인지 비싼 때인지 보여 줍니다.

### <img src="docs/images/icon-coin.png" width="24" alt=""> 제작재료 데카벌이

<img src="docs/images/profit.png" alt="데카벌이 탭. 가공 재료별로 수수료를 뺀 순이익과 추천 제작 방법을 보여 준다.">

판매 수수료 10%를 뺀 순이익입니다. 재료를 사서 만드는 방법과 재료부터 직접 가공하는 방법을 나눠 보여 주니, 팔수록 손해인 품목을 미리 거를 수 있습니다.

<sub>그림 속 가격과 수량, 찜 목록은 모두 예시입니다.</sub>

## 안 될 때

<details>
<summary><b>시세가 새로 안 들어와요</b></summary>

1. 게임에 캐릭터로 접속해 있는지 봐 주세요. 게임을 나중에 켰다면 2분 안에 저절로 연결됩니다.
2. **환경설정 → 게임 → AI 제어**에서 마비노기 모바일 AI 커넥터가 켜져 있는지 봐 주세요. 일주일 동안 쓰지 않으면 꺼집니다.
3. **최저가 지금 수집**을 눌러 주세요.

</details>

<details>
<summary><b>게임을 다른 곳에 설치했어요</b></summary>

기본 위치는 `C:\Nexon\MabinogiMobile`입니다. 다른 곳이라면 Windows 환경 변수 `MOBIMARKET_CLI_PATH`에 `MabinogiMobile_CLI.exe`의 전체 경로를 적고 MobiMarket을 다시 켜 주세요.

</details>

<details>
<summary><b>매물수량이 비어 있어요</b></summary>

아직 조회한 적이 없는 품목입니다. **서버 시세 받기**를 누르거나, 그 품목을 눌러 호가를 불러오면 채워집니다.

</details>

<details>
<summary><b>있던 품목이 목록에서 사라졌어요</b></summary>

시즌이 끝나는 등 거래소에서 없어진 품목은 목록에서 숨깁니다. 찜하거나 직접 추가한 품목은 숨기지 않습니다. 기록은 남아 있고, 거래소에 다시 나오면 돌아옵니다.

</details>

<details>
<summary><b>시세를 가져올 때 게임이 잠깐 끊겨요</b></summary>

게임에서 시세를 읽는 순간 화면이 잠깐 멈칫할 수 있습니다. **주기**를 길게 바꾸면 줄어듭니다.

</details>

<details>
<summary><b>그만 쓰고 싶어요</b></summary>

`mobi_market.exe`와 `mobi_market.db`를 지우면 됩니다. 설치한 것이 없어 따로 제거할 것도 없습니다.

</details>

## 알아 둘 것

- **게임을 대신 조작하지 않습니다.** 게임이 제공하는 AI 커넥터로 시세와 내 캐릭터 정보(서버, 레벨, 직업), 가방, 창고, 보유 데카, 제작 목록과 가공 대기열을 읽기만 합니다. 인게임 즐겨찾기는 동기화 단추를 눌렀을 때만 읽습니다. 메모리를 읽거나 게임 파일을 바꾸지 않습니다.
- **찜과 캐릭터, 가방 정보는 내 PC에만 있습니다.** 서버로 보내지 않습니다.
- **결정은 직접 해 주세요.** 시세는 패치와 매물에 따라 금방 바뀝니다. 계산 결과는 참고용입니다.
- 넥슨과 관계없는 개인 프로젝트입니다.

## 개발자 안내

<details>
<summary><b>직접 빌드하기</b></summary>

Rust 1.87 이상이 필요합니다.

```powershell
git clone https://github.com/seungwoonlee/mobimarket.git
cd mobimarket
cargo test
cargo build --release
```

결과물은 `target/release/mobi_market.exe`입니다.

| 부분 | 쓰는 것 |
|---|---|
| 화면 | `eframe` / `egui`, `egui_plot` |
| 저장 | `rusqlite` (SQLite) |
| 시세 읽기 | 게임에 들어 있는 `MabinogiMobile_CLI.exe` |
| 공유 시세 | `data/bundled_seed.json` → GitHub Pages |

</details>

---

<p align="center"><sub>만든 사람 <a href="https://github.com/seungwoonlee">seungwoonlee</a></sub></p>
