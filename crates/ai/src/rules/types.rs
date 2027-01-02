//! What kind of incident is being described.

use regex::Regex;
use sm_core::{Priority, Service};
use std::sync::LazyLock;

/// Somebody who can't get out by themself.
pub const TRAPPED: &str = "Rescue, person trapped";

pub const FIREWORKS: &str = "Fireworks";

pub struct Kind {
    pub name: &'static str,
    pub category: &'static str,
    pub priority: Priority,
    pub service: Service,
}

use Priority::{P1, P2, P3, P4};
use Service::{Ems, Fire, Other, Police, PublicWorks};

type Row = (&'static str, &'static str, &'static str, Priority, Service);
/// Pattern, name, category, usual priority, usual service. The first that matches wins, so specific ones come first.
#[rustfmt::skip]
const TABLE: &[Row] = &[
    (r"officer (?:down|shot|needs (?:help|assistance))|signal (?:13|thirteen)|10-?13\b|assist (?:the )?officer", "Officer needs help", "violence", P1, Police),
    (r"active (?:shooter|assailant)|mass (?:casualty|shooting)", "Active shooter", "weapon", P1, Police),
    (r"cardiac arrest|cpr (?:in progress|instructions)|not breathing|no pulse|pulseless|working code", "Cardiac arrest", "medical", P1, Ems),
    // "300 DOA" is how an officer closes one: 300 is the report.
    (r"(?:^|[^\s\d] ?)\bdoa\b", "Person found dead", "medical", P3, Ems),
    (r"chok(?:ing|ed)", "Choking", "medical", P1, Ems),
    (r"gunshot (?:wound|victim)|\bshooting\b|person shot|subject shot|been shot|(?:man|woman|male|female|victim|juvenile|teen) shot|\bgsw\b", "Shooting", "weapon", P1, Police),
    (r"shots? (?:fired|heard)|sounds? of (?:gun ?)?shots|sound of gunfire|gunfire|shotspotter", "Shots fired", "weapon", P1, Police),
    (r"stabbing|stab wound|been stabbed", "Stabbing", "weapon", P1, Police),
    (r"drowning|water rescue|person in the water|swift ?water|(?:kayak|canoe|boat)(?:er|ers|s)? (?:is |has )?(?:overturned|capsized|in distress|flipped)|(?:overturned|capsized) (?:kayak|canoe|boat)", "Water rescue", "rescue", P1, Fire),
    (r"(?:person|persons|people|someone|occupants?) (?:are |is )?(?:trapped|pinned)|entrapment|\bpinned\b", TRAPPED, "rescue", P1, Fire),
    // "Has poured gasoline all over the house": nothing burns yet, and nobody can wait for it.
    (r"\bpour(?:ed|ing|s)? (?:\w+ )?(?:gas|gasoline|lighter fluid|kerosene) (?:all|over|around|inside|throughout|on (?:him|her|them|it|his|my|their|himself|herself|the (?:house|home|car|vehicle|bed|porch|door|floor)))\b|\bthreat\w* to (?:burn|set|light) (?:\w+ ){1,3}(?:down|on fire|up)\b", "Threat to start a fire", "violence", P1, Police),
    (r"(?:working|box alarm for|report of a)? ?(?:structure|house|building|apartment|townhouse|dwelling|basement|kitchen|commercial|residential|high ?rise|attic|roof|garage) (?:is )?(?:on )?fire(?! alarm)|(?:fire|smoke) (?:in|from) (?:the|a) (?:building|house|apartment|structure|basement|dwelling|kitchen)|smoke (?:coming |showing )?from (?:the|a) (?:building|house|roof|apartment|structure|window|basement)|smoke (?:and|or) (?:fire|flames) showing|working fire|(?:stove|oven|electrical|chimney|appliance|dryer|laundry|deck|porch) fire", "Structure fire", "fire", P1, Fire),
    (r"stuck in (?:an |the )?elevator|elevator (?:rescue|entrapment)|occupied elevator|elevator,? occupied|stuck ele\w+,? occupied", "Elevator rescue", "rescue", P3, Fire),
    (r"(?:vehicle|car|auto|truck|bus) (?:is )?(?:on )?fire(?! (?:department|station|engine))", "Vehicle fire", "fire", P2, Fire),
    (r"(?:brush|grass|woods|mulch|wild|tree|outside|trash|dumpster|rubbish) ?fire|fire in the woods", "Outside fire", "fire", P3, Fire),
    (r"(?:gas|mass) lea?e?[ck]k?\b|gas (?:leak|league|week|odor|main|line)|inside gass?(?:ly|wick)\b|broken gas\b|odor of (?:natural )?gas|smell of gas|natural gas|odor of natural gr?ass", "Gas leak", "hazmat", P2, Fire),
    (r"carbon monoxide|\bc\.?o\.? (?:alarm|detector|leak)\b", "Carbon monoxide alarm", "hazmat", P2, Fire),
    (r"hazmat|hazardous material|chemical spill|fuel spill", "Hazmat", "hazmat", P2, Fire),
    (r"(?:automatic |commercial |residential )?fire alarm|smoke (?:alarm|detector)|alarm bells|water ?flow alarm|alarm sounding|pull station", "Fire alarm", "alarm", P3, Fire),
    (r"(?:wires?|liars) (?:down|arcing|burning|hanging)|\bwired? ?down\b|\b(?:downed|live) wires?\b|\b(?:low|down)[- ]?hanging (?:wire|cable|power ?line)s?\b|electrical (?:hazard|odor|problem)|power ?lines? down|transformer|arcing", "Wires down", "utility", P3, Fire),
    (r"odor of smoke|smell of smoke|smoke (?:condition|investigation|in the area)|haze of smoke", "Smoke investigation", "fire", P2, Fire),
    (r"rollover|overturned (?:vehicle|car)|(?:collision|crash|accident|mvc|mva|pdc|pic)s? with (?:injur(?:y|ies)|entrapment)|person(?:al)? (?:injury|engine|endure|injured) (?:collision|accident|crash)|injury (?:collision|crash|accident)|\bper[sc]\w+,? (?:\w+ ){0,2}collision\b|(?:pedestrian|(?:bi|motor)?cyclist) (?:was |has been )?(?:struck|hit)|struck by (?:a )?(?:vehicle|car)|(?:motorcycle|bicycle|auto) (?:accident|crash|collision|versus)|(?:auto|vehicle|car) (?:vs|versus) ped(?:estrian)?", "Crash with injuries", "crash", P2, Fire),
    (r"hit and run|hit-and-run|\bfsgi\b|fail(?:ed|ure|ing)? to stop and (?:give|render)", "Hit and run", "crash", P3, Police),
    (r"(?:vehicle|traffic|motor vehicle|car|auto|property damage) (?:collision|crash|accident)|collision|fender bender|\bmv[ac]\b|\bcrash\b|\baccident\b|10-?50\b|(?:vehicle|car|truck|suv|van|bus) (?:\w+ )?into (?:an? |the )?(?:wall|building|house|tree|pole|store|fence|(?:another |other |parked )?(?:car|vehicle))\b|(?:trailer|car|truck|vehicle|suv|van|bus) (?:versus|vs) (?:car|truck|vehicle|suv|van|bus|pole|tree)", "Crash", "crash", P3, Police),
    // "Reported unconscious person" is often written down as "report on conscious person". Nobody is sent to one of those.
    (r"overdose|\bnarcan\b|unresponsive|unconscious|\bconscious person|passed out|not responsive", "Unconscious person", "medical", P1, Ems),
    (r"(?:decreased?|altered) (?:the )?(?:l[oe]c\b|lc\b|lcls\b|velocity\b|illicit\b|llc\b|(?:level of )?consciousness|mental status)|\bdecreased? (?:to |the )?l\.? ?[cdflrst][a-z.]{0,4}\d?\b", "Decreased consciousness", "medical", P2, Ems),
    (r"troubled? breathing|difficulty breathing|shortness of breath|breathing (?:problem|difficult)|respiratory distress|asthma|\bsob\b", "Trouble breathing", "medical", P2, Ems),
    (r"chest pains?|\bchest ?(?:ain|pane|stain|tain)\b|\bchest ?(?:bane|ane|stain|aim)\b|(?:charlie|delta) test (?:lane|pain)\b|heart attack|cardiac (?:problem|event)|\bstemi\b|heart (?:problem|palpitations)", "Chest pain", "medical", P2, Ems),
    (r"\bstroke\b|\bcva\b|\bcharlie cba\b|slurred speech|facial droop", "Stroke", "medical", P2, Ems),
    (r"seizures?|seizing|convulsion", "Seizure", "medical", P2, Ems),
    (r"allergic reaction|electric rea?(?:ct|ction|ligion)\b|anaphyla", "Allergic reaction", "medical", P2, Ems),
    (r"diabetic|low blood sugar|hypoglyc", "Diabetic problem", "medical", P2, Ems),
    (r"childbirth|in labor|imminent (?:birth|delivery)|pregnan|contractions", "Pregnancy", "medical", P2, Ems),
    (r"hemorrhag|(?:heavy|severe|uncontrolled|active) bleeding|bleeding|laceration", "Bleeding", "medical", P2, Ems),
    (r"(?:suicidal|\bsuicide\b|attempted suicide|suicide attempt|threatening suicide|jumper)", "Suicidal person", "welfare", P2, Police),
    (r"has fallen|fallen (?:person|patient|subject)|fall (?:victim|with injury|injury)|\bfell\b|a fall\b|for the fall|\bfall e?valuation|lift assist|ground[- ]level fall|\bfall from|\bfall[,.]|\b(?:alpha|bravo|charlie|delta|omega) falls?\b", "Fall", "medical", P3, Ems),
    (r"assault in progress|aggravated assault|armed (?:subject|person|man|suspect)|(?:man|person|subject|suspect|male) with a (?:gun|knife|weapon|handgun|firearm)|brandish|at gunpoint|(?:has|had|with|holding|waving|pulled) (?:a |the )?(?:gun|knife|handgun|firearm|machete)\b", "Person with a weapon", "weapon", P1, Police),
    // Dispatchers send it as a priority 2, whatever else they say of it.
    (r"\bweapons? disturbance", "Weapons disturbance", "weapon", P2, Police),
    (r"carjack", "Carjacking", "violence", P1, Police),
    (r"(?:armed |strong[- ]arm(?:ed)? |commercial |bank )?robbery|hold ?up|been robbed", "Robbery", "violence", P1, Police),
    (r"home invasion|(?:burglary|break ?in|breaking and entering|b and e) (?:is )?in progress", "Burglary in progress", "theft", P1, Police),
    (r"(?:burglar|burglary|intrusion|panic|hold ?up|residential|commercial|business|silent|audible|bank) alarm|alarm (?:company|drop)", "Burglar alarm", "alarm", P3, Police),
    (r"burglary|break ?in\b|breaking and entering|broken into", "Burglary", "theft", P3, Police),
    (r"domestic (?:violence|disturbance|dispute|in progress|assault)|\bdomestic\b", "Domestic", "violence", P2, Police),
    (r"\bfight(?:ing)?\b|\bbrawl\b|\baffray\b", "Fight", "violence", P2, Police),
    (r"\bassault(?:ed)?\b|\bbattery\b", "Assault", "violence", P2, Police),
    (r"(?:vehicle|foot|car|in) pursuit|\bpursuit\b|chasing|running (?:north|south|east|west)bound|foot bail|took off running|vehicle fail(?:ed|ing) to (?:stop|yield)|\bbailed out\b", "Pursuit", "pursuit", P1, Police),
    (r"stolen (?:vehicle|auto|car|tag)|auto theft|theft of (?:a )?(?:vehicle|auto)", "Stolen vehicle", "theft", P3, Police),
    (r"shoplift(?:er|ing)?|\btheft\b|larceny|\bstole\b|stealing|package thief", "Theft", "theft", P4, Police),
    (r"missing (?:person|child|juvenile|adult|male|female)|runaway|amber alert|silver alert|walked away from", "Missing person", "missing", P2, Police),
    (r"(?:welfare|wellness|well-?being) check|check (?:on )?(?:the )?welfare|check the welfare", "Welfare check", "welfare", P3, Police),
    (r"mental (?:health|subject|patient)|emotionally disturbed|\bedp\b|psychiatric|behavioral emergency|\bpsych\b", "Mental health call", "welfare", P3, Police),
    (r"suspicious (?:person|people|auto|vehicle|subject|male|female|activity|package|situation|car|man)|prowler", "Suspicious person or vehicle", "suspicious", P3, Police),
    (r"trespass", "Trespassing", "disturbance", P4, Police),
    (r"vandali[sz]|destruction of property|malicious", "Vandalism", "disturbance", P4, Police),
    (r"noise (?:complaint|disturbance)|loud (?:music|party)|disorderly|disturbance|unwanted (?:guest|person|subject)|refusing to leave|panhandl", "Disturbance", "disturbance", P3, Police),
    (r"disabled (?:vehicle|motorist)|road (?:hazard|obstruction)|debris in the road|traffic (?:hazard|control|light|signal)|tree (?:down|blocking|in the road)|abandoned vehicle|stranded motorist", "Traffic hazard", "traffic", P4, Police),
    (r"traffic stop|vehicle stop|pulling (?:one )?over|out with (?:a )?(?:vehicle|traffic)", "Traffic stop", "traffic", P4, Police),
    (r"drunk driver|\bdui\b|\bdwi\b|impaired driver|reckless driver|driving under", "Impaired driver", "traffic", P3, Police),
    (r"(?:dog|animal) bite|bitten by|animal aggressive|aggressive animal|loose (?:dog|animal)|dogs? (?:is |are )?(?:running )?loose|animal (?:complaint|control|cruelty)|injured deer|aggressive dog", "Animal call", "animal", P4, Police),
    (r"water main|flooding|burst pipe|broken pipe|water leak", "Water leak or flooding", "utility", P3, PublicWorks),
    (r"\bsigper\b|\binter(?:person|versus)\b|(?:sick|(?:alpha|bravo|charlie|omega|delta) (?:thick|six|6)) (?:person|subject|male|female)|\bvomiting\b|\bfever\b|general (?:illness|weakness)|abdominal pain|back pain|\bdizz|\bnausea|\bfainting|syncop|altered mental|high blood pressure|\bpain\b|injured (?:person|subject|male|female)|\binjury\b|medical (?:emergency|call|alarm|assist)|ill person|\bambulance (?:needed|requested)", "Sick or injured person", "medical", P3, Ems),
    (r"\bunknown emergency\b", "Unknown emergency", "medical", P2, Ems),
    (r"\bfire ?works?\b", FIREWORKS, "disturbance", P3, Police),
    (r"explosion|bomb threat|suspicious device", "Explosion or bomb threat", "hazmat", P1, Fire),
    (r"\bfire(?: is| was)? (?:already |now )?out\b", "Fire, already out", "fire", P3, Fire),
    (r"elev\w+ malfunction|elevator (?:problem|alarm)|stuck elevator", "Elevator problem", "other", P4, Fire),
    (r"\b(?:citizens?|public) assist\b|\bassist(?:ing)? (?:a |the )?citizen", "Citizen assist", "other", P3, Fire),
    // Heard as "211 hang up" and "hang up 211" too, or with the unit number run into it: "34911 hang up".
    (r"(?:[29]11|\b9-1-1|\b9 1 1)'?s? (?:silent )?hang[- ]?ups?\b|\bhang[- ]?ups? [29]11\b", "911 hang-up", "welfare", P3, Police),
    (r"\bwreckers? requested\b", "Wrecker requested", "traffic", P4, Police),
    (r"\bmeets? (?:with )?(?:the |a )?citizen", "Meet the citizen", "other", P4, Police),
    (r"investigate|\binvestigation\b|public service|service call|\blockout\b|locked (?:in|out)", "Service call", "other", P4, Other),
];

/// Common kinds as speech engines write them when they mishear. Loose, so only asked about a dispatch whose reason is otherwise unknown.
#[rustfmt::skip]
const HEARD: &[(&str, &str)] = &[
    (r"\bstroble\b", "trouble breathing"),
    (r"\becho,? (?:target|carti\w*|cardi\w*|30 at a) (?:ar)?rest\b|\bcar[dt]i\w*[ -]k?arr?est\b|\bcardiac,? rest\b", "cardiac arrest"),
    (r"\b(?:charlie|delta)(?:'?s)? (?:features?|fissures?|caesars?)\b", "seizure"),
    (r"\bcharlie'?s? (?:cba|bba)\b", "stroke"),
    (r"\b(?:truck|structure) (?:hire|higher)\b|\bstructure (?:air|dire)\b", "structure fire"),
    (r"\bgas (?:lake|link|lead|lick|leaf|leap)\b", "gas leak"),
    // "Fire alarm, routine response". With "Rd" it needs the "response" too: there is a Fireline Road somewhere.
    (r"\bfire ?line,? (?:routine|rd\.?,? (?:team )?response)\b", "fire alarm"),
    (r"\bunder an? emergency\b", "unknown emergency"),
    (r"\binter(?:pret\w*|person),? (?:fall|(?:of|for|from) (?:all|a? ?fall))\b|\bpersonal (?:to )?fall\b", "a fall"),
    (r"\b(?:t[ro]+b\w*|triple|troubled?) (?:breath|breed|brew|read|lead)ing?\b", "trouble breathing"),
    (r"\bjust pain\b|\bjess pa(?:in|yne)\b|\bchest(?:bane|ain|aine|ane)\b|\bchesapeane\b|\bchastain\b|\bchestdane\b|\btess pain\b|\btashane\b|\bleach,? spain\b|\b(?:charlie|delta),? (?:chesapeake|chestnut|testing|hot problems?)\b", "chest pain"),
    (r"\bover ?do(?:me|m|nes?|ugh)\b", "overdose"),
    (r"\bhe?mr[ie]dge\b|\bhemron\b|\bemeridge\b|\bhemoridge\b", "bleeding"),
    (r"\bdecreased? (?:osc|oc|als ?1)\b", "decreased loc"),
    (r"\bpersonal in \w+|\bpersonal (?:in|re|ex)clusion\b|\bpersonal (?:\w+ )?(?:inter|under|entry|anger|re|in)[ -]?cl[ou]\w+\b", "personal injury accident"),
    // Only collisions are read out as "personal" something with the level of care right behind it.
    (r"\bpersonal (?:[a-z][\w-]* ){1,3}[bdpv]-?l(?:s\b|f\b|ist\b)", "personal injury accident"),
    (r"\b(?:one|1) slump(?:ed)?\b", "unconscious person"),
    (r"\bhome,? (?:fire|file),? (?:l\w+|arm\w+)\b", "fire alarm"),
    (r"\b(?:l+\.? ?r\.?|al[iv]\w+) malfunction\b", "elevator problem"),
    (r"\btroubled? bridge\b|\btro+b?ring\b|\btrobr\w+\b", "trouble breathing"),
    (r"\binter(?:perts?|prest)\b", "sick person"),
    (r"\bsmall (?:alpine|outsize) fire\b", "outside fire"),
    (r"\bservice call,? (?:for )?(?:a )?(?:seal|sea|ceo) alarm\b|\b(?:seal|ceo) alarm\b", "carbon monoxide"),
    (r"\b(?:service call,? (?:lift|list|mist)|(?:list|mist) assist)\b", "lift assist"),
    (r"\b(?:strip|second|sit|seek|thick|5th|fifth) person\b|\bsickperson\b|\bs(?:uper|eg) ?person\b|\b(?:6|six)[ -]?person\b|\bsixersen\b|\bsaid person\b|\bsick (?:preston|crest)\b|\b(?:alpha|bravo|charlie|delta|omega) (?:6|six|thick|sick)\b|\b(?:one|1) down\b|\binterperton\b|\binjured versus\b|\badominal\b|\b(?:alpha|bravo|charlie|delta|omega) (?:(?:5|6|five|six) (?:person|cursor)|un\w+ person)\b", "sick person"),
    (r"\b(?:service|fisk) hall (?:\d|one|two)\b", "service call"),
    // Whatever word was written down: only one kind is read out this way with the level of care right behind it.
    (r"\b[\w']+,? (?:breath|breed|read)ing?,? (?:als|bls)\b|\b[\w']+,? (?:breath|breed|read)ing?,? als ?\d|^(?:[\w']+ ){0,2}breathing$", "trouble breathing"),
    (r"\b\w+ evaluation,? routine\b", "a fall"),
    (r"\bwires? (?:now|time)\b", "wires down"),
    (r"\bwarfare (?:check|with)\b", "welfare check"),
    (r"\b(?:ticket and|hidden and|hit in) run\b", "hit and run"),
    (r"\b[\w-]*person,? [bdp]ls\b", "sick person"),
];
static HEARD_AS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| HEARD.iter().map(|(p, means)| (Regex::new(&format!("(?i)(?:{p})")).expect("heard pattern"), *means)).collect());

/// The AI's name for a kind that has one already: "Fall Evaluation Routine", "Decreased LOC". One that says more than ours stays.
pub fn usual_name(name: &str) -> Option<Kind> {
    static VAGUE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:sick|ill|injured|sick or injured)(?: (?:person|subject|patient))?$").expect("regex"));
    if VAGUE.is_match(name.trim()) {
        return find("sick person").into_iter().next();
    }
    // "Need a striker" is a wrecker, misheard. They are asked for all day, so only the name is put right and no rule opens a call for one.
    static WRECKER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:need(?:s|ed)? )?(?:an? )?(?:wrecker|striker|tracker|rutger)s?(?: (?:needed|request))?$").expect("regex"));
    if WRECKER.is_match(name.trim()) {
        return find("wrecker requested").into_iter().next();
    }
    find(name).into_iter().next().or_else(|| heard(name)).filter(|k| !matches!(k.name, "Sick or injured person" | "Service call"))
}

/// Police shorthand: "B for a minor 802 Oak Street" is an accident and "a local 437 Elm" an alarm, with the address right after.
/// An ambulance's "local" is something else.
pub fn police_short(text: &str) -> Option<Kind> {
    static SHORT: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| [
        (r"(?i)\bwilford,? check", "welfare check"),
        // FSGI, failure to stop and give information, as it is misheard.
        (r"(?i)\b(?:fgi|s?sgi|fhg?i|fsg|fs[dj]?i)\b", "fsgi"),
        (r"(?i)\bminor,? (?:at )?(?:\d{3,}|\d{1,2}[- ]\d{1,3})\b", "minor accident"),
        (r"(?i)\blocal (?:call )?alarm\b", "residential alarm"),
        (r"(?i)\blocal,? (?:at )?(?:[1-8]\d{2}|9[02-9]\d|91[02-9]|\d{4,}|\d{1,2}[- ]\d{1,3})\b", "residential alarm"),
    ].into_iter().map(|(p, means)| (Regex::new(p).expect("regex"), means)).collect());
    SHORT.iter().find(|(re, _)| re.is_match(text)).and_then(|(_, means)| find(means).into_iter().next())
}

/// What a dispatch was most likely for when its reason was misheard.
pub fn heard(text: &str) -> Option<Kind> {
    // "Home Fire, Alarm": a pause written down in the middle of the reason.
    if find(text).is_empty() && let Some(k) = find(&text.replace(',', "")).into_iter().next() {
        return Some(k);
    }
    let (_, means) = HEARD_AS.iter().find(|(re, _)| re.find_iter(text).any(|m| !STREET.is_match(&text[m.end()..])))?;
    find(means).into_iter().next()
}

static KINDS: LazyLock<Vec<(Regex, &'static Row)>> = LazyLock::new(|| {
    // `regex` has no look-ahead; the few exclusions written as (?!...) are applied by `excluded`.
    TABLE.iter().map(|r| (Regex::new(&format!("(?i)(?:{})", AHEAD.replace_all(r.0, ""))).expect("type pattern"), r)).collect()
});
static AHEAD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\(\?!(?:[^()]|\([^()]*\))*\)").expect("regex"));
static NOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:no|not|negative|without|denies|denied|unfounded|false|wasn'?t|isn'?t|nothing|no signs? of|no evidence of)(?: \w+)?\s+(?:a |any |the )?$").expect("regex"));

fn excluded(name: &str, after: &str) -> bool {
    let after = after.trim_start().to_lowercase();
    match name {
        // "House fire, alarm, routine" is an alarm as well; "house fire, alarms sounding" is a fire.
        "Structure fire" => after.starts_with("alarm") || after.strip_prefix(", alarm").is_some_and(|a| a.starts_with(',') || a.starts_with(" routine")),
        "Vehicle fire" => ["department", "station", "engine"].iter().any(|w| after.starts_with(w)),
        _ => false,
    }
}

/// "Battery Lane" is an address. "Personal injury accident highway" is still a crash.
static STREET: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^ (?:Street|St|Avenue|Ave|Road|Rd|Drive|Dr|Lane|Ln|Court|Ct|Place|Pl|Way|Terrace|Ter|Circle|Cir|Boulevard|Blvd|Parkway|Pkwy|Trail|Highway|Hwy)\b").expect("regex"));

static CHASED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:dogs?|animals?|pit ?bulls?|coyotes?|hogs?)\b[^.]*\bchas(?:ing|ed)\b|\bchased by (?:a |an |the |two )?(?:\w+ )?(?:dogs?|animals?|pit ?bulls?)\b").expect("regex"));

/// Fireworks that set something alight, lie about, or come up where somebody has a gun are told beside what happened, which is the kind.
static ONLY_TOLD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(?:on fire|dumpsters?|trash|burn\w*|smok\w*|smolder\w*|flames?|extinguish\w*|causes?|caused|due to|triggered|car meet|guns?|handguns?|pistols?|rifles?|shotguns?|kni(?:fe|ves)|weapons?|armed|threat\w*)\b|\bfire ?works? (?:related|stands?|box(?:es)?|debris|incident)\b").expect("regex"));
/// "Shooting off fireworks", "fireworks, they have been shooting off all evening": nobody has a gun.
/// "Shooting in the air while fireworks are going off" may be one.
fn shoots_fireworks(text: &str, hit: regex::Match) -> bool {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^((?: \w+){0,3}?) fire ?works?\b").expect("regex"));
    static OFF: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^ (?:(?:them|those|these|it) )?off\b").expect("regex"));
    static ANY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bfire ?works?\b").expect("regex"));
    let is_apart = |between: &str| between.split_whitespace().any(|w| matches!(w.to_lowercase().as_str(), "or" | "and" | "not" | "versus" | "vs" | "while" | "maybe" | "possibly" | "possible"));
    let after = &text[hit.end()..];
    matches!(hit.as_str().to_lowercase().as_str(), "shooting" | "been shot") && (NAMED.captures(after).is_some_and(|c| !is_apart(&c[1])) || OFF.is_match(after) && ANY.is_match(text))
}

/// Every kind described, in the order the table ranks them. Denied ones ("no fire") are left out.
pub fn find(text: &str) -> Vec<Kind> {
    let mut out: Vec<Kind> = vec![];
    // "A loose dog chasing the reporter" is no police pursuit.
    let by_animal = CHASED.is_match(text) && !text.to_lowercase().contains("pursuit");
    for (re, (_, name, category, priority, service)) in KINDS.iter() {
        let hit = re.find_iter(text).find(|m| !NOT.is_match(&text[..m.start()]) && !excluded(name, &text[m.end()..]) && (*category == "crash" || !STREET.is_match(&text[m.end()..])) && !(*name == "Shooting" && shoots_fireworks(text, *m)));
        if hit.is_some() && !(by_animal && *name == "Pursuit") && !(*name == FIREWORKS && ONLY_TOLD.is_match(text)) {
            out.push(Kind { name, category, priority: *priority, service: *service });
        }
    }
    // "Disturbance, fireworks" is how they are sent out.
    if out.iter().any(|k| k.name == FIREWORKS) {
        out.retain(|k| k.name != "Disturbance");
    }
    out
}

/// The part about the call being sent out: "vandalism on Oak Street, Midtown holding a welfare check" goes on with calls that wait.
/// A man holding a knife isn't one of those.
pub fn sent_out(text: &str) -> &str {
    static WAITING: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bholding (?:an?|the|two|three|(?:a )?couple(?: of)?) ").expect("regex"));
    let Some(at) = WAITING.find(text).map(|m| m.start()) else { return text };
    let is_wait = !find(&text[at..]).is_empty() && !find(&text[at..]).iter().any(|k| k.category == "weapon" && k.priority == P1 || k.name == "Threat to start a fire");
    if is_wait && !find(&text[..at]).is_empty() { &text[..at] } else { text }
}

/// "Engine 2, commercial alarm": what a fire engine is sent to is no burglary, unless somebody says so.
pub fn is_for_police(text: &str) -> bool {
    static SAID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)burglar|intrusion|intruder|panic|hold ?up|robbery|break[- ]?in").expect("regex"));
    SAID.is_match(text)
}

/// Words that describe incidents and so never belong to a street name read without its type.
pub fn is_word(w: &str) -> bool {
    matches!(w, "chest" | "pain" | "fall" | "sick" | "injured" | "unconscious" | "trouble" | "breathing" | "structure" | "house" | "vehicle" | "alarm" | "assault" | "domestic" | "burglary" | "robbery" | "theft" | "suspicious" | "welfare" | "disturbance"
        | "cardiac" | "stroke" | "seizure" | "gas" | "smoke" | "collision" | "person" | "subject" | "caller" | "patient" | "apartment" | "suite" | "engine" | "medic" | "ambulance" | "truck" | "ladder" | "battalion" | "rescue" | "squad" | "tower" | "charlie" | "delta" | "echo" | "bravo" | "alpha"
        | "priority" | "channel" | "tac" | "talkgroup" | "box" | "station" | "monday" | "tuesday" | "wednesday" | "thursday" | "friday" | "saturday" | "sunday" | "hundred" | "copy" | "received" | "roger" | "okay" | "yes" | "negative" | "affirmative" | "there" | "they" | "what" | "when" | "you" | "will" | "have" | "has" | "had" | "can" | "please" | "hello" | "unit" | "units" | "command" | "hours" | "time")
}

#[cfg(test)]
mod tests {
    use super::*;
    fn first(s: &str) -> &'static str {
        find(s).first().map_or("", |k| k.name)
    }

    #[test]
    fn kinds() {
        for (said, want) in [
            ("4200 Battery Lane, chest pain", "Chest pain"), ("12 Battery Lane, ALS1", ""), ("assault and battery", "Assault"), ("for the house fire", "Structure fire"), ("automatic fire alarm, commercial building fire alarm", "Fire alarm"), ("chest pain, 54 year old", "Chest pain"),
            ("there's no fire, chest pain", "Chest pain"), ("negative weapons seen", ""), ("personal injury collision with entrapment", "Rescue, person trapped"), ("collision, no injuries", "Crash"), ("personal engine collision, BLS", "Crash with injuries"), ("decrease the LCA ALS 1", "Decreased consciousness"),
            ("male with a gun", "Person with a weapon"), ("check the welfare", "Welfare check"), ("smoke in the building", "Structure fire"), ("Weapons disturbance 1200 Sample Drive", "Weapons disturbance"), ("weapon disturbance, he has a knife", "Person with a weapon"), ("weapons disturbance, boyfriend has poured gasoline all over the house", "Threat to start a fire"), ("she is threatening to burn the house down", "Threat to start a fire"), ("threatening to light it on fire", "Threat to start a fire"), ("he was pouring gas in his car", ""), ("vehicle on fire", "Vehicle fire"), ("subject fell down the stairs", "Fall"),
            ("the residential burglar alarm", "Burglar alarm"), ("test one two", ""), ("Alpha thick person", "Sick or injured person"), ("fall evaluation, routine response", "Fall"), ("Bravo Falls, Box Area 45", "Fall"), ("smoke from the building", "Structure fire"), ("Niagara Falls Road", ""), ("inside gas league", "Gas leak"), ("Inside Gasswick, Box", "Gas leak"), ("stuck elevator occupied", "Elevator rescue"), ("Hartford Ave, Elevator Occupied, Box", "Elevator rescue"), ("Elevary Malfunction Routine", "Elevator problem"), ("elevator malfunction", "Elevator problem"), ("7th floor, fire out", "Fire, already out"), ("smoke from the building", "Structure fire"),
            ("electrical hazard inside", "Wires down"), ("the wired down on Main", "Wires down"), ("suspicious people", "Suspicious person or vehicle"), ("vehicle backed into a wall", "Crash"), ("he got into the car", ""), ("put the car into the garage", ""), ("six person tent", ""), ("Personal Injury Accident Highway, BLS", "Crash with injuries"), ("Person Injury Accident Highway", "Crash with injuries"), ("Charlie CBA", "Stroke"), ("Decrease LSE, ALS1", "Decreased consciousness"), ("decreased LCALS1", "Decreased consciousness"), ("Decrease L.C., ALS1", "Decreased consciousness"), ("Decrease to LCLS1", "Decreased consciousness"), ("decreased left shoulder movement", ""), ("Unknown Emergency, Ambulance 5", "Unknown emergency"), ("house fire, alarms sounding", "Structure fire"), ("fall valuation, routine", "Fall"),
        ] {
            assert_eq!(first(said), want, "{said}");
        }
    }

    #[test]
    fn a_dog_that_chases_somebody_is_no_pursuit() {
        assert_eq!(first("Animal aggressive, there is a loose dog in the area chasing and barking at the reporter"), "Animal call");
        assert_eq!(first("Units chasing a white sedan on Main Street"), "Pursuit");
        assert_eq!(first("K9 unit in pursuit, dog is chasing him"), "Pursuit");
    }

    #[test]
    fn fireworks_are_no_shooting() {
        for (said, want) in [
            ("It is going to be fireworks at 1200 Sample Point, the whole neighborhood, they have been shooting off all evening", FIREWORKS), ("30 people in the street shooting the fireworks into his yard", FIREWORKS), ("a neighbor having a party and shooting fireworks at each other", FIREWORKS),
            ("fireworks have been shot off behind her house", FIREWORKS), ("Disturbance fireworks, 1200 Sample Drive", FIREWORKS), ("discharge fire works 1200 Sample Drive", FIREWORKS), ("Weapons disturbance, fireworks", "Weapons disturbance"),
            ("a subject shooting in the air while fireworks going off", "Shooting"), ("shooting or fireworks, 1200 Sample Drive", "Shooting"), ("a shooting, caller thought it was fireworks", "Shooting"), ("fireworks or shots fired", "Shots fired"), ("male has been shot, fireworks in the area", "Shooting"),
            ("dumpster fire, obvious cause fireworks", "Outside fire"), ("fireworks in a dumpster by building 17", ""), ("structure fire due to fireworks", "Structure fire"), ("waiting by the firework stand", ""), ("neighbor reported to use a gun against him because he was popping fireworks", ""), ("threatening them over the fireworks", ""), ("kids popping fireworks, injured person, burnt his throat", "Sick or injured person"),
        ] {
            assert_eq!(first(said), want, "{said}");
        }
        for ai in ["Fireworks call", "Disturbing fireworks", "Discharge fireworks"] {
            assert_eq!(usual_name(ai).map_or("", |k| k.name), FIREWORKS, "{ai}");
        }
    }

    #[test]
    fn calls_that_wait_are_not_the_one_sent_out() {
        for (said, want) in [
            ("Juvenile vandalized the property on Oak Street, midtown holding a welfare check, checking the 504 holding an alarm", "Vandalism"), ("Mental health call on Elm Street. Uptown holding a family disturbance.", "Mental health call"),
            ("Uptown holding a disturbance at Oak and Main", "Disturbance"), ("Disturbance, male holding a knife", "Person with a weapon"), ("Disturbance, she is holding a baby", "Disturbance"), ("Weapons disturbance, boyfriend is holding a lighter and has poured gasoline all over the house", "Threat to start a fire"), ("Disturbance on Oak Street, midtown holding a weapons disturbance", "Disturbance"), ("Disturbance on Oak Street, midtown holding a robbery", "Disturbance"),
            ("Charles 86 it's an FSGI, 1200 Sample Forest Drive", "Hit and run"), ("238 meet the citizen 1300 Sample Brook Lane", "Meet the citizen"), ("3 boy meets citizen", "Meet the citizen"), ("Boy for a 911 hang up 1200 Sample Drive", "911 hang-up"), ("B for hang up 211 Sample Park", "911 hang-up"), ("911 hang up, disturbance in the background", "Disturbance"), ("She hung up on them", ""), ("Engine 2, citizen assist at 1200 Sample Court", "Citizen assist"),
        ] {
            assert_eq!(first(sent_out(said)), want, "{said}");
        }
    }

    #[test]
    fn misheard_kinds() {
        for (said, want) in [
            ("Tillery Drive, trobal breathing", "Trouble breathing"), ("Tobel breathing", "Trouble breathing"), ("Home Fire, Alarm, Routine Response", "Fire alarm"), ("House Fire, Alarm, Routine Response", "Fire alarm"), ("Trouble, Breathing, ALS1", "Trouble breathing"), ("Battery, Lane, BLS", ""), ("pediatric triple breathing", "Trouble breathing"), ("Delta trouble reading", "Trouble breathing"),
            ("Jess Payne, ALS1", "Chest pain"), ("Delta Chesapeake", "Chest pain"), ("Chesapeake Street", ""), ("Chastain Drive, BLS", ""), ("Delta Chestnut Street", ""),
            ("Personal In Reactivant", "Crash with injuries"), ("one down, BLS", "Sick or injured person"), ("Delta, Unmuttered Person", ""), ("Delta Unmuttered Person", "Sick or injured person"), ("service call, seal alarm", "Carbon monoxide alarm"), ("service call, list assist", "Fall"), ("Charlie Overdome", "Unconscious person"),
            ("Charlie Chestdane, Box Area 5", "Chest pain"), ("Stroble, ALS1", "Trouble breathing"), ("Echo Target Arrest", "Cardiac arrest"), ("Cardi-Karrest ALS2", "Cardiac arrest"), ("Cardiac Rest ALS 2", "Cardiac arrest"), ("Delta Fissure", "Seizure"), ("Charlie's BBA", "Stroke"), ("Truck Hire, High Rise", "Structure fire"), ("Total breathing, ALS1", "Trouble breathing"), ("Control of breathing", "Trouble breathing"), ("Troubled Breedin", "Trouble breathing"), ("reading the plate", ""), ("he is awake and breathing fine", ""), ("3-person BLS routine", "Sick or injured person"), ("Sleepperson, BLS", "Sick or injured person"), ("one person in the car", ""), ("Law evaluation, routine", "Fall"),
            ("Interpretive of all, BLS routine", "Fall"), ("Interperson for all BLS", "Fall"), ("Hartford Drive, Gas Lake, Engine 5", "Gas leak"), ("Hartford Drive, Gas Link", "Gas leak"), ("Gas Lake Road, BLS", ""), ("Hartford Ave, Fireline Routine", "Fire alarm"), ("Fireline Rd. Response", "Fire alarm"), ("Fireline Rd, BLS", ""),
            ("Personal Inclusion BLS", "Crash with injuries"), ("the personal reclusion, Engine 712", "Crash with injuries"), ("the personal reclusion B-List, Hartford Road", "Crash with injuries"), ("Hartford Ave, Personal Interclosing, VLS", "Crash with injuries"), ("Personal and Devotion BLS", "Crash with injuries"), ("personal reclotion BLS", "Crash with injuries"), ("personal fall BLS", "Fall"), ("warfare check at the store", "Welfare check"), ("start for the ticket and run", "Hit and run"), ("your personal vehicle", ""), ("personal belongings in the car", ""), ("Tillery Drive, 1 slump, Medic 5", "Unconscious person"), ("one slumped over the wheel", "Unconscious person"),
            ("Home Fire Lone, Retained Response", "Fire alarm"), ("home file armor routine", "Fire alarm"), ("LLR malfunction, routine", "Elevator problem"), ("Alvander malfunction", "Elevator problem"), ("Troubled Bridge, ALS1", "Trouble breathing"), ("Troubled Bridge Road", ""), ("Interprest and BLS", "Sick or injured person"),
            ("Structure Air Multi-Family", "Structure fire"), ("under an emergency", "Unknown emergency"), ("decreased ALS1", "Decreased consciousness"), ("6 person BLS routine", "Sick or injured person"), ("Alpha 6, Box Area 4107", "Sick or injured person"), ("Superperson BLS", "Sick or injured person"),
        ] {
            assert_eq!(heard(said).map_or("", |k| k.name), want, "{said}");
        }
        assert!(HEARD.iter().all(|h| !find(h.1).is_empty()));
    }

    #[test]
    fn one_name_for_one_kind() {
        for (ai, want) in [("Striker", "Wrecker requested"), ("Wreckers", "Wrecker requested"), ("Vehicle tracker stolen", ""), ("Fall Evaluation Routine", "Fall"), ("Decreased LOC", "Decreased consciousness"), ("Decreased LEC", "Decreased consciousness"), ("Conscious person", "Unconscious person"), ("Conscious and alert", ""), ("Sick", "Sick or injured person"), ("Brushfire", "Outside fire"), ("Suspicious person/vehicle", "Suspicious person or vehicle"), ("Abdominal pain", ""), ("Custody dispute", ""), ("High rise fire", "Structure fire")] {
            assert_eq!(usual_name(ai).map_or("", |k| k.name), want, "{ai}");
        }
    }

    #[test]
    fn every_row_uses_a_known_category() {
        assert!(TABLE.iter().all(|r| sm_core::CATEGORIES.contains(&r.2)));
    }
}
