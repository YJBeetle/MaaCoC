#!/usr/bin/env python3
"""从 .sc 合成供 MAAFW 匹配的卡牌模板。

    python3 scripts/refresh-cards/export_cards.py var/coc-unpack/sc/ui.sc

产出 assets/image/Cards/{Unit,Squad,Hero,Spell,Siege}/<卡牌名>.png。
"""

from __future__ import annotations

import argparse
import json
import math
import os
import sys
import tempfile
from pathlib import Path
from typing import NamedTuple

from PIL import Image, ImageDraw, ImageOps

# 同级拿 scframes，上一级 scripts/ 拿共用的 KTX 解码 sctx2png
HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent)]
import scframes          # noqa: E402
import scrender          # noqa: E402
import sctx2png          # noqa: E402

REPO = HERE.parents[1]

# 卡牌名、SC 符号、可选的卡面图层，以及特殊卡底。
# Unit 沿用原模板的编号前缀，方便按兵种顺序浏览。
class CardSpec(NamedTuple):
    name: str
    symbol: str
    image_layer: int | None = None
    background_layer: str | None = None
    background_symbol: str | None = None
    extra_masks: tuple[tuple[float, float, float, float], ...] = ()


UNIT_CARDS = (
    CardSpec("0_Barbarian", "icon_unit_barbarian"),
    CardSpec("1_Archer", "icon_unit_archer"),
    CardSpec("3_Giant", "icon_unit_giant"),
    CardSpec("4_Goblin", "icon_unit_goblin"),
    CardSpec("5_Breaker", "icon_unit_wallbreaker"),
    CardSpec("6_Balloon", "icon_unit_balloon"),
    CardSpec("7_Wizard", "icon_unit_wizard"),
    CardSpec("8_Healer", "icon_unit_healer"),
    CardSpec("9_Dragon", "icon_unit_dragon"),
    CardSpec("10_P.E.K.K.A", "icon_unit_pekka"),
    CardSpec("11_BabyDragon", "icon_unit_babydragon"),
    CardSpec("12_Miner", "icon_unit_miner"),
    CardSpec("13_ElectroDragon", "icon_unit_lightningDragon", image_layer=1),
    CardSpec("14_Yeti", "icon_unit_yeti"),
    CardSpec("15_DragonRider", "icon_unit_dragon_rider"),
    CardSpec("16_ElectroTitan", "icon_unit_electrotitan"),
    CardSpec("17_RootRider", "icon_unit_root_rider"),
    CardSpec("18_Thrower", "icon_unit_thrower"),
    CardSpec("19_MeteorGolem", "icon_unit_splitgolem", image_layer=1),
    CardSpec("50_Minion", "icon_unit_gargoyle"),
    CardSpec("51_HogRider", "icon_unit_boarRider"),
    CardSpec("52_Valkyrie", "icon_unit_warriorGirl"),
    CardSpec("53_Golen", "icon_unit_golem"),
    CardSpec("54_Witch", "icon_unit_witch"),
    CardSpec("55_LavaHound", "icon_unit_tiny"),
    CardSpec("56_Bowler", "icon_unit_troll"),
    CardSpec("57_IceGolem", "icon_unit_iceGolem"),
    CardSpec("58_Headhunter", "icon_unit_headhunter"),
    CardSpec("59_ApprenticeWarden", "icon_unit_apprentice"),
    CardSpec("60_Druid", "icon_unit_druid_bear"),
    CardSpec("61_Furnace", "icon_unit_furnace"),
    CardSpec("62_RuinWitch", "icon_unit_ruinwitch", image_layer=1),
    CardSpec("63_RoyaleGhost", "icon_unit_royale_ghost", background_layer="attack_button_2"),
    CardSpec("100_Broom", "icon_unit_majo", background_layer="attack_button_2"),
    CardSpec("101_BarbarianKicker", "icon_unit_footballbarbarian", background_layer="attack_button_2"),
    CardSpec("102_M.E.C.H.A", "icon_unit_mecha", background_layer="attack_button_2"),
    CardSpec("103_BattleRam", "icon_unit_battleram_cc", background_layer="attack_button_2"),
    CardSpec("104_IceWizard", "icon_unit_icewizard", background_layer="attack_button_2"),
    CardSpec("105_DebtCollector", "icon_unit_goblin_tax_collector", background_layer="attack_button_2"),
    CardSpec("106_GiantThrower", "icon_unit_footballgiant", background_layer="attack_button_2"),
    CardSpec("107_Firecracker", "icon_unit_firecracker", background_layer="attack_button_2"),
    CardSpec("108_RamRider", "icon_unit_cookie_ramrider", background_layer="attack_button_2"),
    CardSpec("109_PartyWizard", "icon_unit_partyWizard", background_layer="attack_button_2"),
    CardSpec("110_MeteorGolem", "icon_unit_splitgolem", background_layer="attack_button_2"),
    CardSpec("111_IceMinion", "icon_unit_ice_minion", background_layer="attack_button_2"),
    CardSpec("112_Lavaloon", "icon_unit_lavaloon", background_layer="attack_button_2"),
    CardSpec("113_Barcher", "icon_unit_barcher", background_layer="attack_button_2"),
    CardSpec("114_TotemThrower", "icon_unit_totem_thrower", background_layer="attack_button_2"),
    CardSpec("115_WitchGolem", "icon_unit_gravegolem", background_layer="attack_button_2"),
    CardSpec("116_FrostYeti", "icon_unit_christmas_yeti", background_layer="attack_button_2"),
    CardSpec("117_BashBuck", "icon_unit_supermiemie", background_layer="attack_button_2"),
    CardSpec("SuperBarbarian", "icon_unit_elite_barbarian", background_layer="attack_button_3"),
    CardSpec("SuperArcher", "icon_unit_elite_archer", background_layer="attack_button_3"),
    CardSpec("SuperGiant", "icon_unit_elite_giant", background_layer="attack_button_3"),
    CardSpec("SneakyGoblin", "icon_unit_elite_goblin", background_layer="attack_button_3"),
    CardSpec("SuperWallBreaker", "icon_unit_elite_wallbreaker", background_layer="attack_button_3"),
    CardSpec("RocketBalloon", "icon_unit_elite_balloon", background_layer="attack_button_3"),
    CardSpec("SuperWizard", "icon_unit_elite_wizard", background_layer="attack_button_3"),
    CardSpec("SuperDragon", "icon_unit_elite_dragon", background_layer="attack_button_3"),
    CardSpec("InfernoDragon", "icon_unit_elite_infernodragon", background_layer="attack_button_3"),
    CardSpec("SuperMiner", "icon_unit_elite_miner", background_layer="attack_button_3"),
    CardSpec("SuperYeti", "icon_unit_elite_yeti", background_layer="attack_button_3"),
    CardSpec("SuperMinion", "icon_unit_elite_minion", background_layer="attack_button_3"),
    CardSpec("SuperHogRider", "icon_unit_elite_hogrider", background_layer="attack_button_3"),
    CardSpec("SuperValkyrie", "icon_unit_elite_valkyrie", background_layer="attack_button_3"),
    CardSpec("SuperWitch", "icon_unit_elite_witch", background_layer="attack_button_3"),
    CardSpec("IceHound", "icon_unit_elite_icehound", background_layer="attack_button_3"),
    CardSpec("SuperBowler", "icon_unit_elite_bowler", background_layer="attack_button_3"),
)
HERO_CARDS = (
    CardSpec("King", "icon_hero_barbarianKing"),
    CardSpec("Queen", "icon_hero_archerQueen"),
    # 咏王右下角的飞行/地面模式切换开关是其他英雄没有的动态区域。
    CardSpec("Warden", "icon_hero_grandwarden",
             extra_masks=((0.4, 0.67, 0.96, 0.93),)),
    CardSpec("Prince", "icon_hero_minionprince"),
    CardSpec("Mars", "icon_hero_warriorPrincess"),
    CardSpec("Duke", "icon_hero_dragonDuke"),
)
SQUAD_CARDS = (
    CardSpec("BarchSquad", "icon_barcher_squad"),
    CardSpec("GiantWizardSquad", "icon_giant_wizard_squad"),
    CardSpec("WallBreakerSquad", "icon_wall_breaker_squad"),
    CardSpec("MinionSquad", "icon_minion_squad"),
    CardSpec("BalloonSquad", "icon_balloon_squad"),
    CardSpec("GolemWitchSquad", "icon_golem_witch_squad"),
    CardSpec("HogRiderSquad", "icon_hog_rider_squad"),
    CardSpec("MinerSquad", "icon_miner_squad"),
    CardSpec("HealerSquad", "icon_healer_squad"),
    CardSpec("PekkaTitanSquad", "icon_pekka_etitan_squad"),
    CardSpec("DragonSquad", "icon_dragon_squad"),
    CardSpec("BabyDragonSquad", "icon_baby_dragon_squad"),
)
SPELL_CARDS = (
    CardSpec("SpellLightning", "icon_spell_lightning"),
    CardSpec("SpellHealing", "icon_spell_healing"),
    CardSpec("SpellRage", "icon_spell_rage"),
    CardSpec("SpellJump", "icon_spell_jump"),
    CardSpec("SpellFreeze", "icon_spell_freeze"),
    CardSpec("SpellClone", "icon_spell_clone"),
    CardSpec("SpellInvisibility", "icon_spell_invisibility"),
    CardSpec("SpellRecall", "icon_spell_recall"),
    CardSpec("SpellRevive", "icon_spell_hero_revive"),
    CardSpec("SpellPoison", "icon_spell_toxic"),
    CardSpec("SpellEarthquake", "icon_spell_earthquake"),
    CardSpec("SpellSpeed", "icon_spell_speedup"),
    CardSpec("SpellSkeleton", "icon_spell_skeleton"),
    CardSpec("SpellBat", "icon_spell_bats"),
    CardSpec("SpellTotem", "icon_spell_meteor_tower"),
    CardSpec("SpellOvergrowth", "icon_spell_overgrowth"),
    CardSpec("SpellIceBlock", "icon_spell_ice_block"),
    CardSpec("SpellAngry", "icon_spell_brainwash"),
    CardSpec("SpellHeroic", "icon_spell_heroic"),
)
SIEGE_CARDS = (
    CardSpec("WallWrecker", "icon_unit_siege_machine_Ram", image_layer=0),
    CardSpec("BattleBlimp", "icon_unit_siege_machine_Zeppelin", image_layer=0),
    CardSpec("StoneSlammer", "icon_unit_siege_machine_balloon", image_layer=1),
    CardSpec("SiegeBarracks", "icon_unit_siege_machine_carrier", image_layer=0),
    CardSpec("LogLauncher", "icon_unit_siege_machine_LogLauncher", image_layer=0),
    CardSpec("FlameFlinger", "icon_unit_siege_machine_catapult", image_layer=0),
    CardSpec("BattleDrill", "icon_unit_siege_machine_BattleDrill", image_layer=0),
    CardSpec("TroopLauncher", "icon_unit_siege_machine_commandtower", image_layer=0),
    CardSpec("SkyWagon", "icon_unit_siege_machine_AirTroopLauncher", image_layer=0),
)
# 卡面在各自卡底的原始 SC 画布中的位置。普通卡面约为 83×83，英雄为 83×113。
UNIT_FACE_BOX = (3.5, 24.4, 78.5, 99)
HERO_FACE_BOX = (2.5, -4, 76.5, 98)
SPELL_FACE_BOX = (2.5, 24.4, 77, 99)
# 按 720 高实机卡牌校准：攻城机器肖像居中，略大于普通兵卡面。
SIEGE_FACE_BOX = (1.5, 9, 78.5, 86)
# 英雄肖像的可见网格略有差异，但共享同一个 166×225 的 SC 画布。
HERO_ICON_BOUNDS = (-83, -144.5, 83, 80.5)
# 飞艇肖像的原始画布是 166×180，不能套普通兵的正方形留白。
BLIMP_ICON_BOUNDS = (-83, -128, 83, 52)
BLIMP_FACE_BOX = (5.35, 12.85, 74.65, 82.15)
# 军队总览中，攻城训练营的 180×180 画布中心比 SC 原点高 6。
# 直接按可见网格的最大半径居中会把它缩小成 192×192 画布上的图标。
ARMY_SIEGE_BOUNDS = {
    "BattleBlimp": BLIMP_ICON_BOUNDS,
    "SiegeBarracks": (-90, -96, 90, 84),
}
# 数量、等级等动态内容由 MAAFW 的 green_mask 跳过。
UNIT_MASKS = ((0.39, 0.03, 0.95, 0.2), (0.06, 0.68, 0.4, 0.91))
# 活动援军的箱子、数量和蓝色等级徽章覆盖范围更大，窄边缘受缩放影响。
BATTLE_ONLY_UNIT_CARDS = (
    CardSpec("118_M.O.M.M.A", "icon_unit_momma",
             extra_masks=((0.0, 0.0, 1.0, 0.23), (0.06, 0.62, 0.4, 0.93),
                          (0.0, 0.0, 0.02, 1.0), (0.98, 0.0, 1.0, 1.0),
                          (0.0, 0.98, 1.0, 1.0))),
)
HERO_MASKS = ((0.03, 0.06, 0.43, 0.36), (0.05, 0.68, 0.38, 0.93))
SPELL_MASKS = ((0.39, 0.03, 0.95, 0.21), (0.05, 0.68, 0.38, 0.91))
# 所有攻城机器共用感叹号、等级和底部状态按钮的遮罩。
SIEGE_MASKS = ((0.35, 0.1, 0.62, 0.61),
               (0.04, 0.67, 0.39, 0.95),
               (0.39, 0.64, 0.99, 0.96))
CARD_GROUPS = (
    ("Unit", UNIT_CARDS + BATTLE_ONLY_UNIT_CARDS, "unit_slot", "attack_button", UNIT_FACE_BOX, UNIT_MASKS),
    ("Squad", SQUAD_CARDS, "unit_slot", "attack_button_5", UNIT_FACE_BOX, UNIT_MASKS),
    ("Hero", HERO_CARDS, "hero_slot", 2, HERO_FACE_BOX, HERO_MASKS),
    ("Spell", SPELL_CARDS, "spell_slot", 1, SPELL_FACE_BOX, SPELL_MASKS),
    ("Siege", SIEGE_CARDS, "siege_slot", 1, SIEGE_FACE_BOX, SIEGE_MASKS),
)
GREEN = (0, 255, 0, 255)
MAX_SIZE = 1000
# 根据设备截图缩至 720 高后的实测卡牌尺寸确定卡底倍率。
CARD_SCALE = 1.69 * 720 / 1080
# 全部卡牌先按设备 1080 高的采样密度绘制，再缩至 MAA 的 720 高。
# 最终尺寸仍由 CARD_SCALE 决定；动态区域的纯绿遮罩在缩小后绘制。
CARD_RENDER_SCALE = 1.5
CARD_DOWNSAMPLE = Image.Resampling.BILINEAR
# 配兵抽屉的不可用态，各类别的提亮效果按实际截图校准。
ARMY_GRAY = {"Unit": (0.4, 128), "Spell": (0.6, 60), "Siege": (0.5, 86)}


def scaled_box(box, size):
    left, top, right, bottom = box
    width, height = size
    return (math.floor(left * width), math.floor(top * height),
            math.ceil(right * width), math.ceil(bottom * height))


def unit_icon_bounds(mesh_bounds):
    """保留居中卡面在 SC 坐标系中的透明留白，避免按可见网格裁紧后拉伸。"""
    left, top, right, bottom = mesh_bounds
    # 家乡兵种图标以原点为中心（普通兵半径 83，超级兵半径 150）；
    # 少数新图标使用 0..166 的坐标系，保持它们自己的画布。
    if left < 0 and top < 0:
        radius = max(abs(left), abs(top), abs(right), abs(bottom))
        return (-radius, -radius, radius, radius)
    return mesh_bounds


def fit_face_meshes(meshes, face_bounds, canvas_bounds, face_box):
    """按同类卡牌的固定位置把顶点映射到卡底画布。"""
    left, top, right, bottom = face_box
    min_x, min_y, max_x, max_y = face_bounds
    face_width = math.ceil(max_x - min_x)
    face_height = math.ceil(max_y - min_y)
    factor = max((right - left) / face_width, (bottom - top) / face_height)
    source_center_x = min_x + face_width / 2
    source_center_y = min_y + face_height / 2
    target_center_x = canvas_bounds[0] + (left + right) / 2
    target_center_y = canvas_bounds[1] + (top + bottom) / 2
    fitted = [(page, [(target_center_x + (x - source_center_x) * factor,
                       target_center_y + (y - source_center_y) * factor, u, v)
                      for x, y, u, v in points], color)
              for page, points, color in meshes]
    clip_box = (canvas_bounds[0] + left, canvas_bounds[1] + top,
                canvas_bounds[0] + right, canvas_bounds[1] + bottom)
    return fitted, clip_box


def compose_card(renderer, background_meshes, background_bounds, face_meshes,
                 face_bounds, scale, face_box, masks):
    """卡底、卡面网格在同一画布各绘制一次，再覆盖动态区域。"""
    natural = (math.ceil(background_bounds[2] - background_bounds[0]),
               math.ceil(background_bounds[3] - background_bounds[1]))
    size = tuple(max(1, round(value * scale)) for value in natural)
    if max(size) > MAX_SIZE:
        raise ValueError(f"缩放后尺寸 {size[0]}×{size[1]} 超过 {MAX_SIZE} 像素上限")
    canvas_bounds = (background_bounds[0], background_bounds[1],
                     background_bounds[0] + natural[0],
                     background_bounds[1] + natural[1])
    render_size = tuple(max(1, round(value * CARD_RENDER_SCALE)) for value in size)
    card = Image.new("RGBA", render_size)
    renderer.draw_meshes(card, background_meshes, canvas_bounds)
    # 卡底图层的不透明度低于 50% 时，才把对应位置覆盖成纯绿。
    alpha = card.getchannel("A")
    fitted, clip_box = fit_face_meshes(face_meshes, face_bounds, canvas_bounds,
                                       face_box)
    renderer.draw_meshes(card, fitted, canvas_bounds, clip_box=clip_box)
    # 预乘状态下缩小，避免半透明边缘的 RGB 渗入相邻像素。
    card = card.convert("RGBa").resize(size, CARD_DOWNSAMPLE).convert("RGBA")
    alpha = alpha.resize(size, CARD_DOWNSAMPLE)
    card.paste(GREEN, mask=alpha.point(lambda value: 255 if value < 128 else 0)) # 绿色蒙版 Alpha 阈值
    draw = ImageDraw.Draw(card)
    for box in masks:
        x0, y0, x1, y1 = scaled_box(box, size)
        draw.rectangle((x0, y0, x1 - 1, y1 - 1), fill=GREEN)
    return card.convert("RGB")


def render_cards(sc, out):
    exports = dict(sc.exports())
    renderer = scrender.Renderer(sc, sctx2png.atlas_image)
    out.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".cards-", dir=out.parent) as stage_name:
        stage = Path(stage_name)
        backgrounds = {}
        for group, cards, background_name, default_layer, face_box, masks in CARD_GROUPS:
            group_stage = stage / group
            group_stage.mkdir()
            for card in cards:
                selected_background = card.background_symbol or background_name
                selected_layer = (card.background_layer if card.background_layer is not None
                                  else default_layer)
                key = (selected_background, selected_layer)
                if key not in backgrounds:
                    background_id = exports.get(selected_background)
                    if background_id is None:
                        raise ValueError(f"{group} 缺少卡底符号 {selected_background}")
                    layer = (sc.layer_index(background_id, selected_layer)
                             if isinstance(selected_layer, str) else selected_layer)
                    layer_meshes = list(renderer.meshes(background_id, layer=layer))
                    if not layer_meshes:
                        raise ValueError(f"卡底符号 {selected_background} 图层 {selected_layer} 不可绘制")
                    # hero_slot 顶部还有独立装饰，卡牌画布以指定卡底图层为准。
                    bounds = renderer.bounds(layer_meshes, background_id)
                    if selected_background == "unit_slot":
                        whole = list(renderer.meshes(background_id))
                        bounds = renderer.bounds(whole, background_id)
                    backgrounds[key] = layer_meshes, bounds
                obj_id = exports.get(card.symbol)
                if obj_id is None:
                    raise ValueError(f"{card.name} 缺少卡面符号 {card.symbol}")
                face_meshes = list(renderer.meshes(obj_id, layer=card.image_layer))
                if not face_meshes:
                    raise ValueError(f"{card.name} 的卡面图层不可绘制：{card.symbol}")
                face_bounds = renderer.bounds(face_meshes, obj_id)
                selected_face_box = face_box
                if group == "Siege" and card.name == "BattleBlimp":
                    face_bounds = BLIMP_ICON_BOUNDS
                    selected_face_box = BLIMP_FACE_BOX
                elif group in ("Unit", "Squad", "Siege"):
                    face_bounds = unit_icon_bounds(face_bounds)
                elif group == "Hero":
                    face_bounds = HERO_ICON_BOUNDS
                layer_meshes, bounds = backgrounds[key]
                image = compose_card(renderer, layer_meshes, bounds, face_meshes,
                                     face_bounds, CARD_SCALE,
                                     selected_face_box,
                                     masks + card.extra_masks)
                image.save(group_stage / f"{card.name}.png")
        for group, cards, *_ in CARD_GROUPS:
            target = out / group
            target.mkdir(parents=True, exist_ok=True)
            for card in cards:
                os.replace(stage / group / f"{card.name}.png",
                           target / f"{card.name}.png")
            print(f"导出 {len(cards)} 张 {group} 模板 → {target}")


def render_army_cards(sc, out):
    """配兵抽屉使用独立方形卡底；不复用战斗栏的长方形模板。"""
    exports = dict(sc.exports())
    renderer = scrender.Renderer(sc, sctx2png.atlas_image)
    catalog = []
    for group, cards in (("Unit", UNIT_CARDS), ("Spell", SPELL_CARDS),
                         ("Siege", SIEGE_CARDS)):
        target = out / group
        target.mkdir(parents=True, exist_ok=True)
        for card in cards:
            background = ("train_item_new_spell" if group == "Spell" else
                          "train_item_siege_2025" if group == "Siege" else "train_item_new")
            layer = 0
            if group == "Unit":
                layer_name = {
                    "attack_button_2": "bg2",
                    "attack_button_3": "bg3",
                }.get(card.background_layer, "bg")
                layer = sc.layer_index(exports[background], layer_name)
            meshes = list(renderer.meshes(exports[background], layer=layer))
            bounds = renderer.bounds(meshes, 0)
            size = (216, 250) if group == "Siege" else (116, 116)
            image = Image.new("RGBA", size)
            renderer.draw_meshes(image, meshes, bounds)
            face = list(renderer.meshes(exports[card.symbol], layer=card.image_layer))
            face_bounds = unit_icon_bounds(renderer.bounds(face, 0))
            portrait = Image.new("RGBA", (166, 166))
            renderer.draw_meshes(portrait, face, face_bounds)
            portrait_size = (200, 200) if group == "Siege" else (108, 108)
            portrait = portrait.convert("RGBa").resize(portrait_size, CARD_DOWNSAMPLE).convert("RGBA")
            if group == "Siege":
                train_symbol = card.symbol.replace("_Zeppelin", "_flyer").replace("_Ram", "_ram") + "_train"
                train_face = list(renderer.meshes(exports[train_symbol]))
                train_portrait = Image.new("RGBA", (234, 228))
                renderer.draw_meshes(train_portrait, train_face, (-110, -110, 110, 110))
                image.alpha_composite(train_portrait, (-9, 3))
            else:
                image.alpha_composite(portrait, (4, 4))
            image = image.convert("RGB")
            preview = f"Army/{group}/{card.name}-preview.png"
            image.save(target / f"{card.name}-preview.png")
            # 略过信息按钮、等级、底部人口数和边缘；蒙版在缩放之后绘制。
            draw = ImageDraw.Draw(image)
            masks = ((0, 216, 216, 250), (176, 0, 216, 45),
                     (0, 175, 40, 216), (0, 0, 216, 6),
                     (0, 0, 6, 250), (210, 0, 216, 250)) if group == "Siege" else ((0, 84, 116, 116), (86, 0, 116, 32),
                        (0, 48, 35, 84), (0, 0, 116, 4),
                        (0, 0, 4, 116), (112, 0, 116, 116))
            for box in masks:
                x0, y0, x1, y1 = box
                draw.rectangle((x0, y0, x1 - 1, y1 - 1), fill=GREEN[:3])
            image.save(target / f"{card.name}.png")
            gray_scale, gray_add = ARMY_GRAY[group]
            gray = ImageOps.grayscale(image).point(
                lambda value: min(255, round(value * gray_scale + gray_add))).convert("RGB")
            gray.putdata([GREEN[:3] if rgb == GREEN[:3] else value
                          for rgb, value in zip(image.getdata(), gray.getdata())])
            gray.save(target / f"{card.name}-gray.png")
            # 军队总览缩略图没有底部人口栏，多出左上角数量和右上角移除按钮。
            current = Image.open(target / f"{card.name}-preview.png")
            if group == "Siege":
                current = Image.new("RGBA", (116, 116))
                base_id = exports["train_item_new"]
                current_base = list(renderer.meshes(base_id, layer=sc.layer_index(base_id, "bg")))
                renderer.draw_meshes(current, current_base, renderer.bounds(current_base, 0))
                icon = Image.new("RGBA", (108, 108))
                current_bounds = ARMY_SIEGE_BOUNDS.get(card.name, face_bounds)
                renderer.draw_meshes(icon, face, current_bounds)
                current.alpha_composite(icon, (4, 4))
                current = current.convert("RGB")
            current = current.resize((92, 92), CARD_DOWNSAMPLE)
            draw = ImageDraw.Draw(current)
            for box in ((0, 0, 42, 25), (65, 0, 92, 25),
                        (0, 48, 32, 92), (0, 82, 92, 92),
                        (0, 0, 3, 92), (89, 0, 92, 92)):
                x0, y0, x1, y1 = box
                draw.rectangle((x0, y0, x1 - 1, y1 - 1), fill=GREEN[:3])
            if group == "Siege":
                # 总览中三辆战车的左边缘相隔约 63 像素，只保留左侧 64 像素。
                current = current.crop((0, 0, 64, 92))
            current.save(target / f"{card.name}-current.png")
            catalog.append(dict(id=f"{group}/{card.name}", group=group,
                                name=card.name.split("_", 1)[-1],
                                template=f"Army/{group}/{card.name}.png",
                                currentTemplate=f"Army/{group}/{card.name}-current.png",
                                preview=preview))
    catalog_path = out.parent.parent / "army.json"
    if catalog_path.exists():
        # Keep recognition templates captured from the game’s squad picker.
        catalog.extend(card for card in json.loads(catalog_path.read_text(encoding="utf-8"))
                       if card["id"].startswith("Squad/"))
    catalog_path.write_text(
        json.dumps(catalog, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print(f"导出 {len(catalog)} 张配兵方形卡牌 → {out}")


def main(argv=None):
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("source", type=Path, help="已解压的 .sc 文件")
    ap.add_argument("--out", type=Path, default=REPO / "assets/image/Cards",
                    help="合成模板的输出根目录（默认 assets/image/Cards）")
    ap.add_argument("--army-only", action="store_true", help="只生成配兵方形卡牌")
    args = ap.parse_args(argv)
    try:
        sc = scframes.ScFile(scframes.load_sc(args.source), args.source)
        if not args.army_only:
            render_cards(sc, args.out)
        render_army_cards(sc, args.out.parent / "Army")
    except (OSError, ValueError) as exc:
        ap.exit(1, f"{ap.prog}: {exc}\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())
