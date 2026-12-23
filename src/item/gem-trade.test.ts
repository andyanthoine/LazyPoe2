import {expect,it} from "vitest";
import {parseItem} from "./parser";
import {canPriceCheck,gemQuery} from "./gem-trade";
import {tradeSearch} from "./trade";
import {marketName} from "./market";
import data from "../data/mod-data.json";
import type {ModData} from "./possible-mods";
const gem=parseItem("Item Class: Skill Gems\nRarity: Gem\nRepulsion\n--------\nLevel: 13\nQuality: +5%\n--------\nSockets: G G G")!;
it("enables named gems and uses real gem filters instead of equipment rarity filters",()=>{
 expect(canPriceCheck(gem)).toBe(true);
 const query=gemQuery(gem) as any;
 expect(query.query.type).toBe("Repulsion");
 expect(query.query.filters.misc_filters.filters.gem_level).toEqual({min:13,max:13});
 expect(query.query.filters.misc_filters.filters.gem_sockets).toEqual({min:3});
 expect(query.query.filters.type_filters.filters.rarity).toBeUndefined();
 expect(query.query.filters.type_filters.filters.quality).toEqual({min:5});
 expect(tradeSearch(gem,data as unknown as ModData).query).toEqual(query);
});
it("routes Support Gems to item trade even if an economy name exists",()=>{
 const support={...gem,baseType:"Concussive Runes",gem:{kind:"support" as const,level:1}};
 expect(canPriceCheck(support)).toBe(true);
 expect(marketName(support,data as unknown as ModData,{"Concussive Runes":1})).toBeUndefined();
 expect((gemQuery(support) as any).query.type).toBe("Concussive Runes");
});
it("searches the gem's own level, not the character level it requires",()=>{
 const required=parseItem("Item Class: Skill Gems\nRarity: Gem\nRepulsion\n--------\nLevel: 12\nQuality: +5%\n--------\nRequirements:\nLevel: 61\n--------\nSockets: G G G")!;
 expect(required.gem?.level).toBe(12);
 expect(required.requiredLevel).toBe(61);
 expect((gemQuery(required) as any).query.filters.misc_filters.filters.gem_level).toEqual({min:12,max:12});
});
it("recognizes French and Spanish gems without overwriting gem level from requirements",()=>{
 const frSkill=parseItem("Classe d'objet : Gemmes d'aptitude\nRareté : Gemme\nRépulsion\n--------\nNiveau : 12\nQualité : +5%\n--------\nPrérequis :\nNiveau : 61\n--------\nChâsses : G G G")!;
 expect(frSkill.rarity).toBe("Gem");
 expect(frSkill.gem).toEqual({kind:"skill",level:12,supportSockets:3});
 expect(frSkill.requiredLevel).toBe(61);
 expect(canPriceCheck(frSkill)).toBe(true);

 const frSupport=parseItem("Classe d'objet: Gemmes de soutien\nRareté: Gemme\nSoutien test\n--------\nNiveau: 1\n--------\nNécessite :\nNiveau : 40")!;
 expect(frSupport.rarity).toBe("Gem");
 expect(frSupport.gem).toEqual({kind:"support",level:1});
 expect(frSupport.requiredLevel).toBe(40);

 const esSkill=parseItem("Clase de objeto: Gemas de habilidad\nRareza: Gema\nRepulsión\n--------\nNivel: 12\nCalidad: +5%\n--------\nRequisitos:\nNivel: 61\n--------\nEngarces: G G G")!;
 expect(esSkill.rarity).toBe("Gem");
 expect(esSkill.gem).toEqual({kind:"skill",level:12,supportSockets:3});
 expect(esSkill.requiredLevel).toBe(61);
 expect(canPriceCheck(esSkill)).toBe(true);

 const esSupport=parseItem("Clase de objeto: Gemas de asistencia\nRareza: Gema\nAsistencia test\n--------\nNivel: 1\n--------\nRequisitos:\nNivel: 40")!;
 expect(esSupport.rarity).toBe("Gem");
 expect(esSupport.gem).toEqual({kind:"support",level:1});
 expect(esSupport.requiredLevel).toBe(40);

 const frUncut=parseItem("Classe d'objet: Gemmes d'aptitude brutes\nRareté: Objet monétaire\nGemme d'aptitude brute")!;
 const esUncut=parseItem("Clase de objeto: Gemas de habilidad sin tallar\nRareza: Objetos monetarios\nGema de habilidad sin tallar")!;
 expect(frUncut.gem).toBeUndefined();
 expect(esUncut.gem).toBeUndefined();
});
