// SPDX-FileCopyrightText: 2026 buntOS contributors
// SPDX-License-Identifier: GPL-3.0-or-later

// buntosk: fcitx5의 화면(UI) 부품. buntOS의 화면 키보드가 떠 있는 동안 후보(병음, 한자)를 후보 창 대신 컴포지터로 보내
// 키보드 윗줄에 보이고, 사람이 고른 후보를 넣는다(ARCHITECTURE 5.1).
//
// - 통로: 컴포지터(bunt-comp)가 입력기를 띄우며 준 Wayland 연결의 bunt_ime_v1(comp/protocols/bunt-ime-v1.xml). 컴포지터는
//   자기가 띄운 입력기에만 이 전역을 보인다. 다른 데스크톱에서 돌면 전역이 없어 아무 일도 하지 않는다.
// - fcitx5는 쓸 수 있는(available) UI 가운데 UIPriority가 가장 높은 것 하나만 쓴다. 이 부품은 키보드가 떠 있다고 컴포지터가
//   알린(shown 1) 동안만 쓸 수 있다고 답하므로, 그동안 후보 창(classicui)은 쉬고 키보드가 들어가면 돌아온다.
// - 후보는 쪽으로 나누지 않고 한 번에 보낸다. 화면 키보드에는 쪽을 넘기는 키가 없고 손으로 민다.

#include <cstdint>
#include <cstring>
#include <functional>
#include <memory>
#include <string>
#include <vector>

#include <fcitx-utils/log.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addoninstance.h>
#include <fcitx/addonmanager.h>
#include <fcitx/candidatelist.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <fcitx/text.h>
#include <fcitx/userinterface.h>
#include <fcitx/userinterfacemanager.h>
#include <fcitx-module/wayland/wayland_public.h>

#include "bunt-ime-v1-client-protocol.h"

namespace {

FCITX_DEFINE_LOG_CATEGORY(buntosk, "buntosk");

// 한 번에 보내는 후보의 수. 한 글자 병음("yi")은 후보가 수백 개다. 컴포지터는 512개까지 받는다
constexpr int kMaxCandidates = 500;

// 뜻풀이가 따로 있으면(한자) 붙인다. textWithComment는 fcitx5 5.1.9부터 있다
template <typename Word> fcitx::Text wordText(const Word &word) {
    if constexpr (requires { word.textWithComment(); }) {
        return word.textWithComment();
    } else {
        return word.text();
    }
}

class BuntOsk final : public fcitx::UserInterface {
public:
    explicit BuntOsk(fcitx::Instance *instance) : instance_(instance) {
        auto *wayland = instance_->addonManager().addon("wayland");
        if (wayland == nullptr) {
            return;
        }
        // 이미 있는 연결도 바로 알린다
        created_ = wayland->call<fcitx::IWaylandModule::addConnectionCreatedCallback>(
            [this](const std::string &name, wl_display *display, fcitx::FocusGroup *) {
                connected(name, display);
            });
        closed_ = wayland->call<fcitx::IWaylandModule::addConnectionClosedCallback>(
            [this](const std::string &name, wl_display *) {
                if (name == connection_) {
                    disconnect();
                }
            });
    }

    ~BuntOsk() override { disconnect(); }

    bool available() override { return shown_; }

    // 다른 UI로 넘어간다. 보이던 후보를 치운다
    void suspend() override { send(nullptr); }

    // 이 UI로 넘어왔다. 지금 후보는 shown을 받은 곳에서 다시 그리게 한다
    void resume() override {}

    void update(fcitx::UserInterfaceComponent component,
                fcitx::InputContext *context) override {
        if (component != fcitx::UserInterfaceComponent::InputPanel) {
            return;
        }
        if (context->hasFocus()) {
            send(context);
        } else if (context == context_.get()) {
            send(nullptr);
        }
    }

private:
    void connected(const std::string &name, wl_display *display) {
        // 컴포지터가 띄운 입력기의 연결은 하나다
        if (registry_ != nullptr) {
            return;
        }
        static const wl_registry_listener listener = {
            [](void *data, wl_registry *registry, uint32_t id, const char *interface, uint32_t) {
                auto *self = static_cast<BuntOsk *>(data);
                if (self->ime_ == nullptr &&
                    std::strcmp(interface, bunt_ime_v1_interface.name) == 0) {
                    self->bind(registry, id);
                }
            },
            [](void *, wl_registry *, uint32_t) {},
        };
        connection_ = name;
        display_ = display;
        registry_ = wl_display_get_registry(display);
        wl_registry_add_listener(registry_, &listener, this);
        // 답은 fcitx5의 wayland 부품이 읽어 넘겨준다
        wl_display_flush(display);
    }

    void bind(wl_registry *registry, uint32_t id) {
        static const bunt_ime_v1_listener listener = {
            [](void *data, bunt_ime_v1 *, uint32_t shown) {
                static_cast<BuntOsk *>(data)->setShown(shown != 0);
            },
            [](void *data, bunt_ime_v1 *, uint32_t serial, uint32_t index) {
                static_cast<BuntOsk *>(data)->select(serial, index);
            },
        };
        ime_ = static_cast<bunt_ime_v1 *>(
            wl_registry_bind(registry, id, &bunt_ime_v1_interface, 1));
        bunt_ime_v1_add_listener(ime_, &listener, this);
        wl_display_flush(display_);
        FCITX_LOGC(buntosk, Info) << "candidates can go to the on-screen keyboard";
    }

    // 연결이 닫힌다. 객체는 연결보다 먼저 없앤다
    void disconnect() {
        if (ime_ != nullptr) {
            bunt_ime_v1_destroy(ime_);
            ime_ = nullptr;
        }
        if (registry_ != nullptr) {
            wl_registry_destroy(registry_);
            registry_ = nullptr;
        }
        display_ = nullptr;
        shown_ = false;
        indexes_.clear();
    }

    void setShown(bool shown) {
        if (shown == shown_) {
            return;
        }
        shown_ = shown;
        instance_->userInterfaceManager().updateAvailability();
        // 조합 중에 키보드가 뜨거나 들어갔다. 이어받은 UI가 지금 후보를 그리게 한다
        if (auto *context = instance_->lastFocusedInputContext()) {
            context->updateUserInterface(fcitx::UserInterfaceComponent::InputPanel);
        }
    }

    // 지금 후보를 모두 보낸다. context가 없거나 후보가 없으면 빈 것을 보낸다
    void send(fcitx::InputContext *context) {
        if (ime_ == nullptr) {
            return;
        }
        std::shared_ptr<fcitx::CandidateList> list;
        if (context != nullptr) {
            list = context->inputPanel().candidateList();
        }
        const bool had = !indexes_.empty();
        indexes_.clear();
        list_ = list;
        context_ = context != nullptr ? context->watch()
                                      : fcitx::TrackableObjectReference<fcitx::InputContext>();
        int32_t highlighted = -1;
        if (list && !list->empty()) {
            const int cursor = cursorOf(*list);
            const auto *bulk = list->toBulk();
            // 끝을 모르는 목록은 totalSize가 음수이고, 끝을 넘으면 candidateFromAll이 던진다
            const int total = bulk != nullptr ? bulk->totalSize() : list->size();
            for (int index = 0; (total < 0 || index < total) &&
                                static_cast<int>(indexes_.size()) < kMaxCandidates;
                 ++index) {
                const fcitx::CandidateWord *word = wordAt(*list, index);
                if (word == nullptr) {
                    break;
                }
                if (word->isPlaceHolder()) {
                    continue;
                }
                const std::string text =
                    instance_->outputFilter(context, wordText(*word)).toString();
                if (text.empty()) {
                    continue;
                }
                if (index == cursor) {
                    highlighted = static_cast<int32_t>(indexes_.size());
                }
                // Wayland 메시지는 4096바이트를 넘지 못한다. 컴포지터가 더 짧게 자른다
                bunt_ime_v1_candidate(ime_, fits(text).c_str());
                indexes_.push_back(index);
            }
        }
        if (!had && indexes_.empty()) {
            return;
        }
        ++serial_;
        bunt_ime_v1_candidates(ime_, serial_, highlighted);
        wl_display_flush(display_);
    }

    // 사람이 고른 후보를 넣는다. 그사이 후보가 바뀌었으면 버린다
    void select(uint32_t serial, uint32_t index) {
        auto *context = context_.get();
        const auto list = list_.lock();
        if (!shown_ || serial != serial_ || index >= indexes_.size() || context == nullptr ||
            !list || context->inputPanel().candidateList() != list) {
            FCITX_LOGC(buntosk, Debug) << "dropped a candidate that is gone";
            return;
        }
        if (const auto *word = wordAt(*list, indexes_[index])) {
            word->select(context);
        }
    }

    static const fcitx::CandidateWord *wordAt(const fcitx::CandidateList &list, int index) {
        try {
            if (const auto *bulk = list.toBulk()) {
                return &bulk->candidateFromAll(index);
            }
            return &list.candidate(index);
        } catch (...) {
            return nullptr;
        }
    }

    // 스페이스가 고를 후보. 쪽을 나누지 않으므로 목록 전체에서의 차례다
    static int cursorOf(const fcitx::CandidateList &list) {
        if (const auto *common = dynamic_cast<const fcitx::CommonCandidateList *>(&list)) {
            return common->globalCursorIndex();
        }
        return list.toBulk() == nullptr ? list.cursorIndex() : -1;
    }

    // 너무 긴 후보를 UTF-8 글자 사이에서 자른다
    static std::string fits(const std::string &text) {
        constexpr size_t kMax = 2048;
        if (text.size() <= kMax) {
            return text;
        }
        size_t end = kMax;
        while (end > 0 && (static_cast<unsigned char>(text[end]) & 0xC0) == 0x80) {
            --end;
        }
        return text.substr(0, end);
    }

    fcitx::Instance *instance_;
    std::unique_ptr<fcitx::HandlerTableEntry<fcitx::WaylandConnectionCreated>> created_;
    std::unique_ptr<fcitx::HandlerTableEntry<fcitx::WaylandConnectionClosed>> closed_;
    std::string connection_;
    wl_display *display_ = nullptr;
    wl_registry *registry_ = nullptr;
    bunt_ime_v1 *ime_ = nullptr;
    bool shown_ = false;
    uint32_t serial_ = 0;
    // 마지막으로 보낸 후보: 목록과 글 칸, 보낸 차례마다 목록에서의 차례(빈 자리는 건너뛴다)
    std::weak_ptr<fcitx::CandidateList> list_;
    fcitx::TrackableObjectReference<fcitx::InputContext> context_;
    std::vector<int> indexes_;
};

class BuntOskFactory final : public fcitx::AddonFactory {
public:
    fcitx::AddonInstance *create(fcitx::AddonManager *manager) override {
        return new BuntOsk(manager->instance());
    }
};

} // namespace

// 부품 이름을 붙인 매크로는 fcitx5 5.1.12부터 있다
#ifdef FCITX_ADDON_FACTORY_V2
FCITX_ADDON_FACTORY_V2(buntosk, BuntOskFactory)
#else
FCITX_ADDON_FACTORY(BuntOskFactory)
#endif
