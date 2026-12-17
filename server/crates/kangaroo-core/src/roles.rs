//! The role catalog the setup form offers.
//!
//! This is data, not an enum, the way [`crate::places::METROS`] is data. The
//! wizard asks two questions: first a **kind** of work (one of [`ROLE_KINDS`]),
//! then the **areas** inside that kind (the families whose `kind` matches). A
//! new area is a row here with the title phrases, broad matcher words and job
//! board search terms it needs. [`crate::profile::Profile::to_filters`]
//! compiles the chosen rows into the filter document the scan already reads.
//!
//! The profile stores only the family `key` strings. A catalog edit can add,
//! relabel or retune a family without rewriting anyone's saved profile, and a
//! key that is later removed is kept verbatim so it is never silently lost.

/// One broad kind of work, drawn as a single-select card in the Roles step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleKind {
    /// Stored on the form while editing; the profile still stores family keys.
    pub key: &'static str,
    pub label: &'static str,
    /// Read aloud on the card. It is not drawn as text under the label.
    pub blurb: &'static str,
}

pub const ROLE_KINDS: &[RoleKind] = &[
    RoleKind {
        key: "swe",
        label: "Software engineering",
        blurb: "Build software: web, apps, data, platforms and devices.",
    },
    RoleKind {
        key: "lab",
        label: "Lab",
        blurb: "Hands-on lab and life-science work: testing and research.",
    },
    RoleKind {
        key: "healthcare",
        label: "Healthcare",
        blurb: "Clinical and patient-facing care work.",
    },
    RoleKind {
        key: "engineering",
        label: "Engineering",
        blurb: "Engineering outside software: machines, structures and systems.",
    },
    RoleKind {
        key: "animal_welfare",
        label: "Animal welfare",
        blurb: "Animal care, welfare, veterinary and conservation work.",
    },
    RoleKind {
        key: "finance",
        label: "Finance",
        blurb: "Money, accounts, banking and risk.",
    },
    RoleKind {
        key: "sales",
        label: "Sales",
        blurb: "Selling, business development and customer success.",
    },
    RoleKind {
        key: "marketing_comms",
        label: "Marketing & comms",
        blurb: "Marketing, content, public relations and growth.",
    },
    RoleKind {
        key: "operations",
        label: "Operations",
        blurb: "Operations, projects, administration and logistics.",
    },
    RoleKind {
        key: "policy",
        label: "Policy",
        blurb: "Policy, government and public programs.",
    },
    RoleKind {
        key: "education",
        label: "Education",
        blurb: "Teaching, tutoring and learning design.",
    },
    RoleKind {
        key: "legal",
        label: "Legal",
        blurb: "Legal support, compliance and contracts.",
    },
    RoleKind {
        key: "hr",
        label: "HR",
        blurb: "Recruiting and people operations.",
    },
    RoleKind {
        key: "creative",
        label: "Creative",
        blurb: "Design, visual and writing craft.",
    },
];

/// One selectable area inside a kind. All slices are `'static` so the catalog
/// is a constant: no file to read, nothing that can fail to load.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleFamily {
    /// The string stored in `targets.families` and written to the profile YAML.
    pub key: &'static str,
    pub label: &'static str,
    /// The `key` of the Q1 kind this area belongs to.
    pub kind: &'static str,
    /// Whole phrases copied into `titles_include`.
    pub titles: &'static [&'static str],
    /// Nouns that make a title read as this kind of work ("technician", "researcher").
    pub role_words: &'static [&'static str],
    /// Broadening words copied into `titles_tech_words`. The filter keeps that
    /// YAML name for compatibility; for a lab family these are domain words,
    /// not technologies. A title must hit one role word and one of these.
    pub modifier_words: &'static [&'static str],
    /// Query terms for a keyword board such as Job Bank.
    pub search_nouns: &'static [&'static str],
    /// Extra search strings offered when the candidate wants entry roles.
    pub entry_phrases: &'static [&'static str],
    /// Whether the software-shaped "level II" score gate applies. Only the
    /// software families switch it on.
    pub level_gate: bool,
}

pub const ROLE_FAMILIES: &[RoleFamily] = &[
    // ---- Software engineering. Keys and words are unchanged from the old
    // enum so a profile written before the catalog still compiles the same.
    RoleFamily {
        key: "software",
        label: "Software engineering",
        kind: "swe",
        titles: &[
            "software engineer",
            "software developer",
            "software development engineer",
            "sde",
            "swe",
            "programmer",
        ],
        role_words: &["engineer", "engineering", "developer", "programmer"],
        modifier_words: &[
            "software",
            "computer",
            "application",
            "api",
            "systems",
            "saas",
            "tools",
        ],
        search_nouns: &["software"],
        entry_phrases: &["junior software", "new grad software"],
        level_gate: true,
    },
    RoleFamily {
        key: "frontend",
        label: "Frontend",
        kind: "swe",
        titles: &[
            "frontend engineer",
            "front end developer",
            "front-end developer",
            "ui engineer",
            "web developer",
        ],
        role_words: &["engineer", "engineering", "developer", "programmer"],
        modifier_words: &[
            "frontend",
            "front end",
            "front-end",
            "web",
            "ui",
            "react",
            "javascript",
            "typescript",
        ],
        search_nouns: &["frontend"],
        entry_phrases: &["junior frontend", "new grad frontend"],
        level_gate: true,
    },
    RoleFamily {
        key: "backend",
        label: "Backend",
        kind: "swe",
        titles: &[
            "backend engineer",
            "back end developer",
            "back-end developer",
            "api developer",
            "server engineer",
        ],
        role_words: &["engineer", "engineering", "developer", "programmer"],
        modifier_words: &[
            "backend",
            "back end",
            "back-end",
            "api",
            "server",
            "distributed",
            "microservices",
            "database",
        ],
        search_nouns: &["backend"],
        entry_phrases: &["junior backend", "new grad backend"],
        level_gate: true,
    },
    RoleFamily {
        key: "full_stack",
        label: "Full stack",
        kind: "swe",
        titles: &[
            "full stack engineer",
            "fullstack developer",
            "full-stack developer",
            "full stack developer",
        ],
        role_words: &["engineer", "engineering", "developer", "programmer"],
        modifier_words: &["full stack", "fullstack", "full-stack", "web"],
        search_nouns: &["full stack"],
        entry_phrases: &["junior full stack", "new grad full stack"],
        level_gate: true,
    },
    RoleFamily {
        key: "mobile",
        label: "Mobile",
        kind: "swe",
        titles: &[
            "mobile developer",
            "mobile engineer",
            "ios developer",
            "android developer",
        ],
        role_words: &["engineer", "engineering", "developer", "programmer"],
        modifier_words: &[
            "mobile",
            "ios",
            "android",
            "react native",
            "swift",
            "kotlin",
        ],
        search_nouns: &["mobile"],
        entry_phrases: &["junior mobile", "new grad mobile"],
        level_gate: true,
    },
    RoleFamily {
        key: "data",
        label: "Data",
        kind: "swe",
        titles: &[
            "data engineer",
            "data developer",
            "data platform engineer",
            "analytics engineer",
            "etl developer",
        ],
        role_words: &["engineer", "engineering", "developer", "programmer"],
        modifier_words: &["data", "etl", "pipeline", "warehouse", "analytics", "sql"],
        search_nouns: &["data"],
        entry_phrases: &["junior data", "new grad data"],
        level_gate: true,
    },
    RoleFamily {
        key: "machine_learning",
        label: "Machine learning",
        kind: "swe",
        titles: &[
            "machine learning engineer",
            "ml engineer",
            "ai engineer",
            "mlops engineer",
        ],
        role_words: &["engineer", "engineering", "developer", "programmer"],
        modifier_words: &[
            "machine learning",
            "ml",
            "ai",
            "llm",
            "pytorch",
            "tensorflow",
        ],
        search_nouns: &["machine learning"],
        entry_phrases: &["junior machine learning", "new grad machine learning"],
        level_gate: true,
    },
    RoleFamily {
        key: "devops",
        label: "DevOps / SRE",
        kind: "swe",
        titles: &[
            "devops engineer",
            "site reliability engineer",
            "platform engineer",
            "cloud engineer",
            "infrastructure engineer",
            "sre",
        ],
        role_words: &["engineer", "engineering", "developer", "programmer"],
        modifier_words: &[
            "devops",
            "sre",
            "cloud",
            "infrastructure",
            "kubernetes",
            "terraform",
            "platform",
        ],
        search_nouns: &["devops"],
        entry_phrases: &["junior devops", "new grad devops"],
        level_gate: true,
    },
    RoleFamily {
        key: "qa",
        label: "QA / test",
        kind: "swe",
        titles: &[
            "qa engineer",
            "qa analyst",
            "quality assurance analyst",
            "software tester",
            "test engineer",
            "automation engineer",
        ],
        role_words: &["engineer", "analyst", "tester"],
        modifier_words: &["qa", "test", "automation", "quality"],
        search_nouns: &["qa"],
        entry_phrases: &["junior qa", "new grad qa"],
        level_gate: true,
    },
    RoleFamily {
        key: "security",
        label: "Security",
        kind: "swe",
        titles: &[
            "security engineer",
            "application security engineer",
            "security analyst",
        ],
        role_words: &["engineer", "analyst"],
        modifier_words: &["security", "infosec", "application security"],
        search_nouns: &["security"],
        entry_phrases: &["junior security", "new grad security"],
        level_gate: true,
    },
    RoleFamily {
        key: "embedded",
        label: "Embedded / firmware",
        kind: "swe",
        titles: &[
            "embedded engineer",
            "embedded software engineer",
            "firmware engineer",
        ],
        role_words: &["engineer", "engineering", "developer", "programmer"],
        modifier_words: &["embedded", "firmware", "rtos"],
        search_nouns: &["embedded"],
        entry_phrases: &["junior embedded", "new grad embedded"],
        level_gate: true,
    },
    // ---- Lab and life sciences.
    RoleFamily {
        key: "laboratory",
        label: "Laboratory / lab tech",
        kind: "lab",
        titles: &[
            "laboratory technician",
            "lab technician",
            "lab tech",
            "laboratory technologist",
            "research technician",
            "medical laboratory technician",
            "laboratory assistant",
            "lab assistant",
            "scientific technician",
        ],
        role_words: &[
            "technician",
            "tech",
            "technologist",
            "assistant",
            "scientist",
            "laboratory",
        ],
        modifier_words: &[
            "laboratory",
            "lab",
            "research",
            "clinical",
            "biology",
            "chemistry",
            "microbiology",
            "histology",
            "pathology",
            "sample",
            "assay",
        ],
        search_nouns: &["laboratory technician", "lab technician"],
        entry_phrases: &["entry level lab technician", "junior lab technician"],
        level_gate: false,
    },
    RoleFamily {
        key: "biology",
        label: "Biology / life sciences",
        kind: "lab",
        titles: &[
            "biologist",
            "biological scientist",
            "biology researcher",
            "life science researcher",
            "research associate biology",
            "biology associate",
            "molecular biologist",
            "microbiologist",
        ],
        role_words: &[
            "biologist",
            "scientist",
            "researcher",
            "associate",
            "research",
        ],
        modifier_words: &[
            "biology",
            "biological",
            "life science",
            "life sciences",
            "molecular",
            "cellular",
            "genetics",
            "microbiology",
            "ecology",
        ],
        search_nouns: &["biology", "biological sciences"],
        entry_phrases: &["entry level biologist", "junior biologist"],
        level_gate: false,
    },
    RoleFamily {
        key: "research",
        label: "Research assistant",
        kind: "lab",
        titles: &[
            "research assistant",
            "research associate",
            "research technician",
            "scientific research assistant",
            "research scientist",
            "research aide",
        ],
        role_words: &[
            "research",
            "assistant",
            "associate",
            "scientist",
            "technician",
            "aide",
        ],
        modifier_words: &[
            "research",
            "scientific",
            "laboratory",
            "study",
            "studies",
            "data collection",
            "fieldwork",
            "experiment",
        ],
        search_nouns: &["research assistant", "research associate"],
        entry_phrases: &[
            "entry level research assistant",
            "junior research assistant",
        ],
        level_gate: false,
    },
    // ---- Animal welfare.
    RoleFamily {
        key: "animal_welfare",
        label: "Animal welfare / care",
        kind: "animal_welfare",
        titles: &[
            "animal welfare officer",
            "animal welfare assistant",
            "animal welfare scientist",
            "animal care technician",
            "animal care specialist",
            "animal behavior researcher",
            "animal behaviour researcher",
        ],
        role_words: &[
            "researcher",
            "officer",
            "assistant",
            "technician",
            "specialist",
            "scientist",
            "caretaker",
        ],
        modifier_words: &[
            "animal",
            "animal welfare",
            "animal care",
            "wildlife",
            "veterinary",
            "canine",
            "equine",
            "behavior",
            "behaviour",
            "ethology",
            "conservation",
            "zoo",
            "aquarium",
        ],
        search_nouns: &["animal welfare", "animal care"],
        entry_phrases: &["entry level animal welfare", "junior animal care"],
        level_gate: false,
    },
    RoleFamily {
        key: "veterinary",
        label: "Veterinary",
        kind: "animal_welfare",
        titles: &[
            "veterinary technician",
            "vet tech",
            "veterinary assistant",
            "veterinarian",
            "vet assistant",
        ],
        role_words: &["technician", "assistant", "veterinarian", "tech"],
        modifier_words: &["veterinary", "vet", "animal", "clinical", "practice"],
        search_nouns: &["veterinary technician", "vet tech"],
        entry_phrases: &["entry level veterinary technician", "junior vet tech"],
        level_gate: false,
    },
    RoleFamily {
        key: "wildlife",
        label: "Wildlife / conservation",
        kind: "animal_welfare",
        titles: &[
            "wildlife technician",
            "wildlife biologist",
            "conservation officer",
            "wildlife rehabilitator",
            "park ranger",
        ],
        role_words: &[
            "technician",
            "biologist",
            "officer",
            "rehabilitator",
            "ranger",
        ],
        modifier_words: &[
            "wildlife",
            "conservation",
            "habitat",
            "field",
            "marine",
            "park",
        ],
        search_nouns: &["wildlife technician", "conservation officer"],
        entry_phrases: &[
            "entry level wildlife technician",
            "junior conservation officer",
        ],
        level_gate: false,
    },
    // ---- Healthcare.
    RoleFamily {
        key: "nursing",
        label: "Nursing",
        kind: "healthcare",
        titles: &[
            "registered nurse",
            "nurse",
            "licensed practical nurse",
            "nursing assistant",
            "nurse aide",
        ],
        role_words: &["nurse", "nursing", "aide"],
        modifier_words: &["registered", "licensed", "practical", "clinical", "patient"],
        search_nouns: &["nurse", "nursing"],
        entry_phrases: &["new graduate nurse", "junior nurse"],
        level_gate: false,
    },
    RoleFamily {
        key: "medical_support",
        label: "Medical support",
        kind: "healthcare",
        titles: &[
            "medical assistant",
            "clinical assistant",
            "patient care technician",
            "phlebotomist",
            "medical secretary",
        ],
        role_words: &["assistant", "technician", "phlebotomist", "secretary"],
        modifier_words: &["medical", "clinical", "patient", "phlebotomy", "hospital"],
        search_nouns: &["medical assistant", "clinical assistant"],
        entry_phrases: &["entry level medical assistant", "junior clinical assistant"],
        level_gate: false,
    },
    RoleFamily {
        key: "allied_health",
        label: "Allied health",
        kind: "healthcare",
        titles: &[
            "physiotherapist",
            "occupational therapist",
            "speech language pathologist",
            "dietitian",
            "radiologic technologist",
            "respiratory therapist",
        ],
        role_words: &["therapist", "dietitian", "technologist", "pathologist"],
        modifier_words: &[
            "physiotherapy",
            "physical therapy",
            "occupational",
            "speech",
            "language",
            "radiologic",
            "respiratory",
            "nutrition",
        ],
        search_nouns: &["allied health", "physiotherapist"],
        entry_phrases: &["new grad physiotherapist", "junior occupational therapist"],
        level_gate: false,
    },
    RoleFamily {
        key: "clinical_research",
        label: "Clinical research",
        kind: "healthcare",
        titles: &[
            "clinical research coordinator",
            "clinical research assistant",
            "clinical trials coordinator",
            "study coordinator",
        ],
        role_words: &["coordinator", "assistant", "researcher"],
        modifier_words: &["clinical", "trials", "research", "study", "patient"],
        search_nouns: &["clinical research coordinator", "clinical trials"],
        entry_phrases: &["entry level clinical research coordinator"],
        level_gate: false,
    },
    // ---- Engineering, outside software.
    RoleFamily {
        key: "mechanical",
        label: "Mechanical",
        kind: "engineering",
        titles: &[
            "mechanical engineer",
            "mechanical engineering technologist",
            "design engineer",
            "mechanical designer",
        ],
        role_words: &["engineer", "engineering", "technologist", "designer"],
        modifier_words: &[
            "mechanical",
            "manufacturing",
            "cad",
            "solidworks",
            "thermal",
        ],
        search_nouns: &["mechanical engineer"],
        entry_phrases: &["junior mechanical engineer", "new grad mechanical engineer"],
        level_gate: false,
    },
    RoleFamily {
        key: "electrical",
        label: "Electrical",
        kind: "engineering",
        titles: &[
            "electrical engineer",
            "electronics engineer",
            "electrical engineering technologist",
        ],
        role_words: &["engineer", "engineering", "technologist"],
        modifier_words: &["electrical", "electronics", "power", "circuits", "controls"],
        search_nouns: &["electrical engineer"],
        entry_phrases: &["junior electrical engineer", "new grad electrical engineer"],
        level_gate: false,
    },
    RoleFamily {
        key: "civil",
        label: "Civil / structural",
        kind: "engineering",
        titles: &[
            "civil engineer",
            "structural engineer",
            "civil engineering technologist",
        ],
        role_words: &["engineer", "engineering", "technologist"],
        modifier_words: &[
            "civil",
            "structural",
            "construction",
            "infrastructure",
            "surveying",
        ],
        search_nouns: &["civil engineer"],
        entry_phrases: &["junior civil engineer", "new grad civil engineer"],
        level_gate: false,
    },
    RoleFamily {
        key: "industrial",
        label: "Industrial / manufacturing",
        kind: "engineering",
        titles: &[
            "industrial engineer",
            "manufacturing engineer",
            "process engineer",
            "quality engineer",
        ],
        role_words: &["engineer", "engineering"],
        modifier_words: &[
            "industrial",
            "manufacturing",
            "process",
            "lean",
            "operations",
        ],
        search_nouns: &["industrial engineer", "manufacturing engineer"],
        entry_phrases: &["junior industrial engineer", "new grad industrial engineer"],
        level_gate: false,
    },
    // ---- Finance and accounting.
    RoleFamily {
        key: "financial_analyst",
        label: "Financial analyst",
        kind: "finance",
        titles: &[
            "financial analyst",
            "finance analyst",
            "investment analyst",
            "equity analyst",
            "valuation analyst",
        ],
        role_words: &["analyst", "associate"],
        modifier_words: &["financial", "finance", "investment", "equity", "valuation"],
        search_nouns: &["financial analyst"],
        entry_phrases: &["junior financial analyst", "new grad financial analyst"],
        level_gate: false,
    },
    RoleFamily {
        key: "accounting",
        label: "Accounting",
        kind: "finance",
        titles: &[
            "accountant",
            "staff accountant",
            "auditor",
            "bookkeeper",
            "accounts payable clerk",
        ],
        role_words: &["accountant", "auditor", "clerk", "bookkeeper"],
        modifier_words: &[
            "accounting",
            "audit",
            "payable",
            "receivable",
            "ledger",
            "tax",
        ],
        search_nouns: &["accountant", "staff accountant"],
        entry_phrases: &["junior accountant", "new grad accountant"],
        level_gate: false,
    },
    RoleFamily {
        key: "banking",
        label: "Banking",
        kind: "finance",
        titles: &[
            "banking associate",
            "personal banker",
            "credit analyst",
            "loan officer",
            "branch associate",
        ],
        role_words: &["associate", "banker", "analyst", "officer"],
        modifier_words: &["banking", "credit", "loan", "retail bank", "branch"],
        search_nouns: &["banking associate", "personal banker"],
        entry_phrases: &["entry level banking associate"],
        level_gate: false,
    },
    RoleFamily {
        key: "risk",
        label: "Risk & compliance",
        kind: "finance",
        titles: &[
            "risk analyst",
            "compliance analyst",
            "fraud analyst",
            "risk associate",
        ],
        role_words: &["analyst", "associate", "specialist"],
        modifier_words: &["risk", "compliance", "fraud", "regulatory", "audit"],
        search_nouns: &["risk analyst", "compliance analyst"],
        entry_phrases: &["junior risk analyst"],
        level_gate: false,
    },
    // ---- Sales.
    RoleFamily {
        key: "sales_development",
        label: "Sales development",
        kind: "sales",
        titles: &[
            "sales development representative",
            "business development representative",
            "sdr",
            "bdr",
            "inside sales representative",
        ],
        role_words: &["representative", "sdr", "bdr", "associate"],
        modifier_words: &[
            "sales",
            "business development",
            "inside sales",
            "prospecting",
        ],
        search_nouns: &[
            "sales development representative",
            "business development representative",
        ],
        entry_phrases: &["entry level sdr", "junior bdr"],
        level_gate: false,
    },
    RoleFamily {
        key: "account_executive",
        label: "Account executive",
        kind: "sales",
        titles: &["account executive", "sales executive", "account manager"],
        role_words: &["executive", "manager"],
        modifier_words: &["account", "sales", "new business", "b2b"],
        search_nouns: &["account executive"],
        entry_phrases: &["junior account executive"],
        level_gate: false,
    },
    RoleFamily {
        key: "customer_success",
        label: "Customer success",
        kind: "sales",
        titles: &[
            "customer success manager",
            "customer success associate",
            "client success manager",
        ],
        role_words: &["manager", "associate", "specialist"],
        modifier_words: &["customer success", "client", "retention", "onboarding"],
        search_nouns: &["customer success"],
        entry_phrases: &["junior customer success"],
        level_gate: false,
    },
    // ---- Marketing and communications.
    RoleFamily {
        key: "marketing",
        label: "Marketing",
        kind: "marketing_comms",
        titles: &[
            "marketing coordinator",
            "marketing assistant",
            "marketing specialist",
            "campaign coordinator",
        ],
        role_words: &["coordinator", "assistant", "specialist", "manager"],
        modifier_words: &[
            "marketing",
            "campaign",
            "brand",
            "demand generation",
            "digital",
        ],
        search_nouns: &["marketing coordinator", "marketing assistant"],
        entry_phrases: &["junior marketing coordinator", "new grad marketing"],
        level_gate: false,
    },
    RoleFamily {
        key: "content_social",
        label: "Content & social",
        kind: "marketing_comms",
        titles: &[
            "content coordinator",
            "social media coordinator",
            "copywriter",
            "content specialist",
        ],
        role_words: &["coordinator", "specialist", "writer", "copywriter"],
        modifier_words: &["content", "social media", "copywriting", "editorial"],
        search_nouns: &["content coordinator", "social media coordinator"],
        entry_phrases: &["junior content coordinator"],
        level_gate: false,
    },
    RoleFamily {
        key: "pr_comms",
        label: "PR & communications",
        kind: "marketing_comms",
        titles: &[
            "public relations coordinator",
            "communications coordinator",
            "pr assistant",
            "communications specialist",
        ],
        role_words: &["coordinator", "assistant", "specialist"],
        modifier_words: &["public relations", "communications", "media", "press", "pr"],
        search_nouns: &["communications coordinator", "public relations"],
        entry_phrases: &["junior communications coordinator"],
        level_gate: false,
    },
    RoleFamily {
        key: "growth_seo",
        label: "Growth & SEO",
        kind: "marketing_comms",
        titles: &[
            "growth marketing specialist",
            "seo specialist",
            "digital marketing specialist",
            "sem specialist",
        ],
        role_words: &["specialist", "analyst", "manager"],
        modifier_words: &["growth", "seo", "sem", "digital", "paid search"],
        search_nouns: &["growth marketing", "seo specialist"],
        entry_phrases: &["junior seo specialist"],
        level_gate: false,
    },
    // ---- Operations.
    RoleFamily {
        key: "operations",
        label: "Operations",
        kind: "operations",
        titles: &[
            "operations coordinator",
            "operations analyst",
            "business operations associate",
        ],
        role_words: &["coordinator", "analyst", "associate", "specialist"],
        modifier_words: &["operations", "business operations", "process", "reporting"],
        search_nouns: &["operations coordinator"],
        entry_phrases: &["junior operations coordinator"],
        level_gate: false,
    },
    RoleFamily {
        key: "project_management",
        label: "Project management",
        kind: "operations",
        titles: &[
            "project coordinator",
            "project manager",
            "assistant project manager",
            "program coordinator",
        ],
        role_words: &["coordinator", "manager", "associate"],
        modifier_words: &["project", "program", "delivery", "schedule", "stakeholder"],
        search_nouns: &["project coordinator", "project manager"],
        entry_phrases: &["junior project coordinator", "new grad project coordinator"],
        level_gate: false,
    },
    RoleFamily {
        key: "logistics",
        label: "Logistics & supply chain",
        kind: "operations",
        titles: &[
            "logistics coordinator",
            "supply chain analyst",
            "procurement associate",
            "inventory coordinator",
        ],
        role_words: &["coordinator", "analyst", "associate", "clerk"],
        modifier_words: &["logistics", "supply chain", "procurement", "inventory"],
        search_nouns: &["logistics coordinator", "supply chain analyst"],
        entry_phrases: &["junior logistics coordinator"],
        level_gate: false,
    },
    RoleFamily {
        key: "administration",
        label: "Administration",
        kind: "operations",
        titles: &[
            "administrative assistant",
            "executive assistant",
            "office coordinator",
            "receptionist",
        ],
        role_words: &["assistant", "coordinator", "receptionist"],
        modifier_words: &["administrative", "executive", "office", "front desk"],
        search_nouns: &["administrative assistant", "office coordinator"],
        entry_phrases: &["junior administrative assistant"],
        level_gate: false,
    },
    // ---- Policy and public service.
    RoleFamily {
        key: "policy_analyst",
        label: "Policy analyst",
        kind: "policy",
        titles: &[
            "policy analyst",
            "policy associate",
            "public policy analyst",
            "policy researcher",
        ],
        role_words: &["analyst", "associate", "researcher", "advisor"],
        modifier_words: &["policy", "public policy", "regulation", "legislation"],
        search_nouns: &["policy analyst", "public policy"],
        entry_phrases: &["junior policy analyst", "new grad policy analyst"],
        level_gate: false,
    },
    RoleFamily {
        key: "public_service",
        label: "Public service",
        kind: "policy",
        titles: &[
            "program officer",
            "public service officer",
            "government program assistant",
            "administrative officer",
        ],
        role_words: &["officer", "assistant", "coordinator", "analyst"],
        modifier_words: &[
            "public service",
            "government",
            "program",
            "municipal",
            "federal",
        ],
        search_nouns: &["program officer", "public service"],
        entry_phrases: &["entry level program officer"],
        level_gate: false,
    },
    RoleFamily {
        key: "international_dev",
        label: "International development",
        kind: "policy",
        titles: &[
            "international development officer",
            "development associate",
            "program assistant",
        ],
        role_words: &["officer", "associate", "assistant", "coordinator"],
        modifier_words: &[
            "international development",
            "development",
            "ngo",
            "humanitarian",
        ],
        search_nouns: &["international development", "development officer"],
        entry_phrases: &["junior international development officer"],
        level_gate: false,
    },
    // ---- Education.
    RoleFamily {
        key: "teaching",
        label: "Teaching",
        kind: "education",
        titles: &[
            "teacher",
            "elementary teacher",
            "secondary teacher",
            "substitute teacher",
        ],
        role_words: &["teacher", "educator", "instructor"],
        modifier_words: &["elementary", "secondary", "classroom", "substitute"],
        search_nouns: &["teacher", "elementary teacher"],
        entry_phrases: &["new teacher", "junior teacher"],
        level_gate: false,
    },
    RoleFamily {
        key: "tutoring",
        label: "Tutoring",
        kind: "education",
        titles: &["tutor", "learning coach", "academic tutor"],
        role_words: &["tutor", "coach", "instructor"],
        modifier_words: &["tutoring", "academic", "learning", "math", "english"],
        search_nouns: &["tutor", "learning coach"],
        entry_phrases: &["junior tutor"],
        level_gate: false,
    },
    RoleFamily {
        key: "instructional_design",
        label: "Instructional design",
        kind: "education",
        titles: &[
            "instructional designer",
            "curriculum developer",
            "learning designer",
            "training specialist",
        ],
        role_words: &["designer", "developer", "specialist"],
        modifier_words: &["instructional", "curriculum", "learning", "training"],
        search_nouns: &["instructional designer", "curriculum developer"],
        entry_phrases: &["junior instructional designer"],
        level_gate: false,
    },
    RoleFamily {
        key: "education_support",
        label: "Education support",
        kind: "education",
        titles: &[
            "education assistant",
            "teaching assistant",
            "school support worker",
            "special education assistant",
        ],
        role_words: &["assistant", "support worker", "aide"],
        modifier_words: &["education", "teaching", "school", "special education"],
        search_nouns: &["education assistant", "teaching assistant"],
        entry_phrases: &["entry level education assistant"],
        level_gate: false,
    },
    // ---- Legal and compliance.
    RoleFamily {
        key: "legal_support",
        label: "Legal support",
        kind: "legal",
        titles: &[
            "legal assistant",
            "paralegal",
            "legal secretary",
            "law clerk",
        ],
        role_words: &["assistant", "paralegal", "clerk", "secretary"],
        modifier_words: &["legal", "law", "litigation", "corporate"],
        search_nouns: &["legal assistant", "paralegal"],
        entry_phrases: &["junior legal assistant", "new grad paralegal"],
        level_gate: false,
    },
    RoleFamily {
        key: "compliance",
        label: "Compliance",
        kind: "legal",
        titles: &[
            "compliance analyst",
            "compliance officer",
            "regulatory analyst",
        ],
        role_words: &["analyst", "officer", "specialist"],
        modifier_words: &["compliance", "regulatory", "policy", "audit"],
        search_nouns: &["compliance analyst", "compliance officer"],
        entry_phrases: &["junior compliance analyst"],
        level_gate: false,
    },
    RoleFamily {
        key: "contracts",
        label: "Contracts",
        kind: "legal",
        titles: &[
            "contracts administrator",
            "contract specialist",
            "procurement analyst",
        ],
        role_words: &["administrator", "specialist", "analyst"],
        modifier_words: &[
            "contracts",
            "contract administration",
            "procurement",
            "vendor",
        ],
        search_nouns: &["contracts administrator", "contract specialist"],
        entry_phrases: &["junior contracts administrator"],
        level_gate: false,
    },
    // ---- Human resources.
    RoleFamily {
        key: "recruiting",
        label: "Recruiting",
        kind: "hr",
        titles: &[
            "recruiter",
            "talent acquisition specialist",
            "sourcer",
            "recruiting coordinator",
        ],
        role_words: &["recruiter", "specialist", "sourcer", "coordinator"],
        modifier_words: &["recruiting", "talent acquisition", "sourcing", "hiring"],
        search_nouns: &["recruiter", "talent acquisition"],
        entry_phrases: &["junior recruiter", "new grad recruiter"],
        level_gate: false,
    },
    RoleFamily {
        key: "hr_generalist",
        label: "HR generalist",
        kind: "hr",
        titles: &[
            "hr coordinator",
            "human resources assistant",
            "hr generalist",
            "people operations associate",
        ],
        role_words: &["coordinator", "assistant", "generalist", "associate"],
        modifier_words: &[
            "human resources",
            "hr",
            "people operations",
            "employee relations",
        ],
        search_nouns: &["hr coordinator", "human resources assistant"],
        entry_phrases: &["junior hr coordinator"],
        level_gate: false,
    },
    RoleFamily {
        key: "people_operations",
        label: "People operations",
        kind: "hr",
        titles: &[
            "people operations coordinator",
            "hr analyst",
            "total rewards analyst",
        ],
        role_words: &["coordinator", "analyst", "specialist"],
        modifier_words: &["people operations", "hr", "compensation", "benefits"],
        search_nouns: &["people operations", "hr analyst"],
        entry_phrases: &["junior people operations coordinator"],
        level_gate: false,
    },
    // ---- Design and creative.
    RoleFamily {
        key: "ux_ui",
        label: "UX / UI design",
        kind: "creative",
        titles: &[
            "ux designer",
            "ui designer",
            "product designer",
            "interaction designer",
        ],
        role_words: &["designer", "design"],
        modifier_words: &[
            "ux",
            "ui",
            "product design",
            "interaction",
            "user experience",
        ],
        search_nouns: &["ux designer", "product designer"],
        entry_phrases: &["junior ux designer", "new grad product designer"],
        level_gate: false,
    },
    RoleFamily {
        key: "graphic_design",
        label: "Graphic design",
        kind: "creative",
        titles: &["graphic designer", "visual designer", "brand designer"],
        role_words: &["designer"],
        modifier_words: &["graphic", "visual", "brand", "illustration", "layout"],
        search_nouns: &["graphic designer", "visual designer"],
        entry_phrases: &["junior graphic designer"],
        level_gate: false,
    },
    RoleFamily {
        key: "visual_content",
        label: "Visual content",
        kind: "creative",
        titles: &[
            "video editor",
            "motion designer",
            "multimedia specialist",
            "photographer",
        ],
        role_words: &["editor", "designer", "specialist", "photographer"],
        modifier_words: &["video", "motion", "multimedia", "photography", "editing"],
        search_nouns: &["video editor", "motion designer"],
        entry_phrases: &["junior video editor"],
        level_gate: false,
    },
    RoleFamily {
        key: "writing_editing",
        label: "Writing & editing",
        kind: "creative",
        titles: &["writer", "editor", "copy editor", "technical writer"],
        role_words: &["writer", "editor"],
        modifier_words: &["writing", "editing", "copy", "technical", "editorial"],
        search_nouns: &["writer", "technical writer"],
        entry_phrases: &["junior writer"],
        level_gate: false,
    },
];

/// The kind with this key, or `None` for a key the catalog no longer knows.
pub fn kind(key: &str) -> Option<&'static RoleKind> {
    ROLE_KINDS.iter().find(|kind| kind.key == key)
}

/// All the broad kinds, in the order the wizard draws them.
pub fn kinds() -> &'static [RoleKind] {
    ROLE_KINDS
}

/// The areas in one kind, in catalog order.
pub fn in_kind(kind: &str) -> impl Iterator<Item = &'static RoleFamily> {
    ROLE_FAMILIES
        .iter()
        .filter(move |family| family.kind == kind)
}

/// The family with this key, or `None` for a key the catalog no longer knows.
pub fn family(key: &str) -> Option<&'static RoleFamily> {
    ROLE_FAMILIES.iter().find(|family| family.key == key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique() {
        let mut keys: Vec<&str> = ROLE_FAMILIES.iter().map(|family| family.key).collect();
        let count = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), count);
    }

    #[test]
    fn kind_keys_are_unique() {
        let mut keys: Vec<&str> = ROLE_KINDS.iter().map(|kind| kind.key).collect();
        let count = keys.len();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), count);
    }

    #[test]
    fn every_family_belongs_to_a_kind() {
        for family in ROLE_FAMILIES {
            assert!(
                kind(family.kind).is_some(),
                "family {} names unknown kind {}",
                family.key,
                family.kind
            );
        }
    }

    #[test]
    fn every_kind_has_at_least_one_area() {
        for item in ROLE_KINDS {
            assert!(
                in_kind(item.key).next().is_some(),
                "kind {} has no areas",
                item.key
            );
        }
    }

    #[test]
    fn kinds_and_areas_cover_every_family() {
        let total: usize = ROLE_KINDS
            .iter()
            .map(|item| in_kind(item.key).count())
            .sum();
        assert_eq!(total, ROLE_FAMILIES.len());
    }

    #[test]
    fn the_old_software_keys_still_resolve() {
        for key in [
            "software",
            "frontend",
            "backend",
            "full_stack",
            "mobile",
            "data",
            "machine_learning",
            "devops",
            "qa",
            "security",
            "embedded",
        ] {
            assert!(family(key).is_some(), "missing legacy key {key}");
        }
    }

    #[test]
    fn only_software_families_use_the_level_gate() {
        for family in ROLE_FAMILIES {
            assert_eq!(
                family.level_gate,
                family.kind == "swe",
                "{} has the wrong gate",
                family.key
            );
        }
    }
}
