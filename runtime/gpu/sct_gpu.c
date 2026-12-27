/* sct_gpu.c: the Vulkan back end of the tensor runtime (docs/gpu.md).
 *
 * Built only into programs that call orb.device(). The driver is loaded when the first of these calls asks
 * for a GPU; without one, everything stays on the CPU.
 *
 * Memory: from then on every tensor lives in memory that both the CPU and the GPU see. Moving a tensor to
 * the other device makes a new storage object for the same buffer: nothing is copied.
 *
 * Order: operations are recorded into a batch and submitted together. A buffer remembers the last batch
 * that uses it, so the CPU waits exactly when it needs a buffer the GPU is not done with (sct_gpu_sync).
 * Within a batch a barrier is recorded only in front of an operation that needs the result of an earlier
 * one, or overwrites something that an earlier one uses.
 *
 * Whatever the GPU cannot do returns NULL, and the CPU does it in the same memory. */
#include "sct_tensor.h"

#include "sct_tensor_impl.h"
#define VK_NO_PROTOTYPES /* the functions are loaded at run time, below */
#include "vulkan_core.h"

#ifdef _WIN32
#include <windows.h>
#else
#include <dlfcn.h>
#endif

/* ---- the functions of the driver ---- */

#define GLOBAL_FUNCTIONS(F) F(vkCreateInstance)
#define INSTANCE_FUNCTIONS(F) \
    F(vkDestroyInstance) F(vkEnumeratePhysicalDevices) F(vkGetPhysicalDeviceProperties2) \
    F(vkGetPhysicalDeviceFeatures) F(vkGetPhysicalDeviceMemoryProperties) \
    F(vkGetPhysicalDeviceQueueFamilyProperties) F(vkCreateDevice) F(vkGetDeviceProcAddr)
#define DEVICE_FUNCTIONS(F) \
    F(vkDestroyDevice) F(vkGetDeviceQueue) F(vkDeviceWaitIdle) F(vkCreateBuffer) F(vkDestroyBuffer) \
    F(vkGetBufferMemoryRequirements) F(vkAllocateMemory) F(vkFreeMemory) F(vkBindBufferMemory) \
    F(vkMapMemory) F(vkCreateShaderModule) F(vkDestroyShaderModule) F(vkCreateDescriptorSetLayout) \
    F(vkCreatePipelineLayout) F(vkCreateComputePipelines) F(vkCreatePipelineCache) \
    F(vkGetPipelineCacheData) F(vkCreateDescriptorPool) F(vkResetDescriptorPool) \
    F(vkAllocateDescriptorSets) F(vkUpdateDescriptorSets) F(vkCreateCommandPool) \
    F(vkAllocateCommandBuffers) F(vkBeginCommandBuffer) F(vkEndCommandBuffer) F(vkCmdBindPipeline) \
    F(vkCmdBindDescriptorSets) F(vkCmdDispatch) F(vkCmdPipelineBarrier) F(vkCreateFence) F(vkResetFences) \
    F(vkWaitForFences) F(vkQueueSubmit)

#define DECLARE(NAME) static PFN_##NAME NAME;
GLOBAL_FUNCTIONS(DECLARE)
INSTANCE_FUNCTIONS(DECLARE)
DEVICE_FUNCTIONS(DECLARE)
static PFN_vkGetInstanceProcAddr vkGetInstanceProcAddr;

/* ---- what there is ---- */

#define BATCHES 4        /* batches that can be on their way at the same time */
#define BATCH_OPS 32     /* operations after which a batch is submitted */
#define BATCH_SETS 256   /* dispatches in a batch */
#define PARAM_BYTES (256 << 10)
/* The system resets a GPU that does not answer for some seconds, and the screen stands still while a program
 * keeps it busy: long work is cut into dispatches and batches. Counted in multiplications of a matrix product;
 * an item of any other operation counts as ITEM_WORK of them. */
#ifndef PART_WORK
#define PART_WORK UINT64_C(4000000000)
#endif
#define BATCH_WORK (2 * PART_WORK)
#define ITEM_WORK 50
#define LONGEST (1 << 18) /* items that one invocation goes through one after the other */
#define MAX_BINDINGS 16
#define SLAB (1 << 20)   /* buffers up to SMALL share allocations of this size */
#define SMALL (64 << 10)
#define CLASSES (64 * 8)

/* One allocation of the driver. */
typedef struct slab {
    VkBuffer buffer;
    VkDeviceMemory memory;
    char *map;
} slab;

/* The part of a slab that a storage uses, or a free one in the pool. */
typedef struct buffer {
    slab *s;
    VkDeviceSize offset, size;
    bool own_slab;     /* nobody else is in the slab: it can go back to the driver */
    uint32_t cls;
    int refs;          /* storages: a tensor and the same one on the other device */
    uint64_t last_use; /* the last batch that reads or writes it */
    uint64_t last_write;
    uint32_t read_at, written_at; /* the operations of that batch that did last, counted from 1 */
    uint32_t used;     /* the step in which it was given back */
    struct buffer *next;
} buffer;

typedef struct pipeline {
    const uint32_t *code;
    uint32_t dims, fold;
    VkPipeline p;
    struct pipeline *next;
} pipeline;

typedef struct batch {
    uint64_t number;
    VkCommandBuffer commands;
    VkFence fence;
    VkDescriptorPool sets;
    slab params;
    VkDeviceSize params_used;
    uint32_t ops, dispatches;
    uint64_t work;
} batch;

static struct {
    int state; /* 0: not tried yet, 1: there, -1: none */
    VkInstance instance;
    VkPhysicalDevice physical;
    VkDevice device;
    VkQueue queue;
    VkCommandPool commands;
    VkPipelineCache cache;
    char cache_file[1024];
    VkPhysicalDeviceProperties about;
    bool int64, unified;
    uint32_t memory_type;
    VkDeviceSize alignment;
    VkDescriptorSetLayout set_layout[MAX_BINDINGS + 1]; /* by the number of bindings */
    VkPipelineLayout layout[MAX_BINDINGS + 1];
    pipeline *pipelines[256];
    batch batches[BATCHES];
    uint64_t recording; /* the batch that takes operations now */
    uint64_t submitted, done;
    uint32_t barrier_at; /* operations of the batch up to this one are behind a barrier */
    buffer *pool[CLASSES];
    slab *small; /* where the next small buffer comes from */
    VkDeviceSize small_used;
    uint32_t step;
} g;

static struct {
    int64_t operations, dispatches, batches, barriers, waits, copied, moved, on_cpu;
    const char *names[16]; /* kernels that ran on the CPU */
    int64_t times[16];
} report;

static int lock_;
static void lock(void) {
    if (sct_par_active)
        while (__atomic_test_and_set(&lock_, __ATOMIC_ACQUIRE)) {}
}
static void unlock(void) {
    if (sct_par_active) __atomic_clear(&lock_, __ATOMIC_RELEASE);
}

/* The GPU cannot be used (any more), or not for this: say so once. */
static void warn(const char *what) {
    static bool said = false;
    if (!said) {
        fflush(stdout);
        fprintf(stderr, "scepter: %s\n", what);
    }
    said = true;
}

/* Results that were being computed are lost: going on would give wrong numbers. */
SCT_NORETURN static void lost(const char *what) {
    fflush(stdout);
    fprintf(stderr, "error: the GPU stopped working (%s); run again with SCEPTER_GPU=off\n", what);
    _Exit(70);
}

/* ---- memory ---- */

static bool new_slab(slab *s, VkDeviceSize size) {
    VkBufferCreateInfo b = {.sType = VK_STRUCTURE_TYPE_BUFFER_CREATE_INFO, .size = size,
                            .usage = VK_BUFFER_USAGE_STORAGE_BUFFER_BIT};
    memset(s, 0, sizeof *s);
#ifdef SCT_GPU_LIMIT /* tests: behave as if the GPU had only this much memory */
    static VkDeviceSize taken = 0;
    if (taken + size > SCT_GPU_LIMIT) return false;
    taken += size;
#endif
    if (vkCreateBuffer(g.device, &b, NULL, &s->buffer) != VK_SUCCESS) return false;
    VkMemoryRequirements need;
    vkGetBufferMemoryRequirements(g.device, s->buffer, &need);
    VkMemoryAllocateInfo a = {.sType = VK_STRUCTURE_TYPE_MEMORY_ALLOCATE_INFO, .allocationSize = need.size,
                              .memoryTypeIndex = g.memory_type};
    void *map = NULL;
    if (!(need.memoryTypeBits >> g.memory_type & 1u) ||
        vkAllocateMemory(g.device, &a, NULL, &s->memory) != VK_SUCCESS) {
        vkDestroyBuffer(g.device, s->buffer, NULL);
        return false;
    }
    if (vkBindBufferMemory(g.device, s->buffer, s->memory, 0) != VK_SUCCESS ||
        vkMapMemory(g.device, s->memory, 0, VK_WHOLE_SIZE, 0, &map) != VK_SUCCESS) {
        vkDestroyBuffer(g.device, s->buffer, NULL);
        vkFreeMemory(g.device, s->memory, NULL);
        return false;
    }
    s->map = (char *)map;
    return true;
}

static void free_buffer(buffer *b) {
    vkDestroyBuffer(g.device, b->s->buffer, NULL);
    vkFreeMemory(g.device, b->s->memory, NULL);
    free(b->s);
    free(b);
}

static buffer *new_buffer(uint32_t cls, size_t size) {
    buffer *b = (buffer *)calloc(1, sizeof *b);
    slab *s = NULL;
    if (b == NULL) return NULL;
    b->cls = cls;
    b->size = size;
    if (size <= SMALL) {
        if (g.small == NULL || g.small_used + size > SLAB) {
            s = (slab *)malloc(sizeof *s);
            if (s == NULL || !new_slab(s, SLAB)) goto failed;
            g.small = s; /* the last one is full; its buffers keep it */
            g.small_used = 0;
        }
        b->s = g.small;
        b->offset = g.small_used;
        g.small_used += (size + 255) / 256 * 256; /* no device wants more than 256 */
        return b;
    }
    s = (slab *)malloc(sizeof *s);
    if (s == NULL || !new_slab(s, size)) goto failed;
    b->s = s;
    b->own_slab = true;
    return b;
failed:
    free(s);
    free(b);
    return NULL;
}

static void finish(uint64_t number);

/* Give buffers of the pool back to the driver that were last used before step `since`. */
static void trim(uint32_t since) {
    for (int c = 0; c < CLASSES; c++) {
        buffer **at = &g.pool[c];
        while (*at != NULL) {
            buffer *b = *at;
            if (!b->own_slab || b->used >= since || b->last_use > g.done) {
                at = &b->next;
                continue;
            }
            *at = b->next;
            sct_count_bytes(0, -(int64_t)b->size);
            free_buffer(b);
        }
    }
}

void sct_gpu_trim(void) {
    if (g.state != 1) return;
    trim(g.step);
    g.step++;
}

bool sct_gpu_shares(void) { return g.state == 1; }

/* A buffer for `s`. The CPU writes to its own right away, so they must not be in use any more. */
void sct_gpu_alloc(sct_storage *s) {
    size_t size;
    uint32_t cls = sct_size_class(s->bytes < 256 ? 256 : s->bytes, &size);
    lock();
    buffer **at = &g.pool[cls];
    if (s->device == SCT_CPU)
        while (*at != NULL && (*at)->last_use > g.done) at = &(*at)->next;
    buffer *b = *at;
    if (b != NULL) {
        *at = b->next;
        sct_count_bytes(0, -(int64_t)size);
    } else {
        b = new_buffer(cls, size);
        if (b == NULL) { /* full: wait for the GPU, give back everything unused, and try once more */
            finish(g.recording);
            trim(UINT32_MAX);
            b = new_buffer(cls, size);
        }
    }
    if (b != NULL) {
        b->refs = 1;
        sct_count_bytes((int64_t)size, 0);
    }
    unlock();
    if (b == NULL) {
        warn("the GPU's memory is full, using the CPU for what does not fit");
        s->ptr = sct_buffer_new(s->bytes);
        return;
    }
    s->gpu = b;
    s->ptr = b->s->map + b->offset;
}

void sct_gpu_free(sct_storage *s) {
    buffer *b = (buffer *)s->gpu;
    lock();
    if (--b->refs == 0) {
        b->used = g.step;
        b->next = g.pool[b->cls];
        g.pool[b->cls] = b;
        sct_count_bytes(-(int64_t)b->size, (int64_t)b->size);
    }
    unlock();
}

bool sct_gpu_unique(const sct_storage *s) { return ((buffer *)s->gpu)->refs == 1; }

/* ---- batches ---- */

static batch *slot(uint64_t number) { return &g.batches[number % BATCHES]; }

/* Wait until batch `number` is done. */
static void wait_for(uint64_t number) {
    while (g.done < number) {
        batch *b = slot(g.done + 1);
        VkResult r = vkWaitForFences(g.device, 1, &b->fence, VK_TRUE, UINT64_C(120000000000));
        if (r != VK_SUCCESS) lost(r == VK_TIMEOUT ? "no answer for two minutes" : "it was reset");
        g.done++;
    }
}

static void begin(void) {
    g.recording++;
    batch *b = slot(g.recording);
    if (g.recording > BATCHES) wait_for(g.recording - BATCHES); /* the slot is still on its way */
    b->number = g.recording;
    b->ops = b->dispatches = 0;
    b->work = 0;
    b->params_used = 0;
    g.barrier_at = 0;
    VkCommandBufferBeginInfo info = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_BEGIN_INFO,
                                     .flags = VK_COMMAND_BUFFER_USAGE_ONE_TIME_SUBMIT_BIT};
    if (vkResetFences(g.device, 1, &b->fence) != VK_SUCCESS ||
        vkResetDescriptorPool(g.device, b->sets, 0) != VK_SUCCESS ||
        vkBeginCommandBuffer(b->commands, &info) != VK_SUCCESS)
        lost("no new commands");
}

static void barrier(batch *b, VkPipelineStageFlags to, VkAccessFlags access) {
    VkMemoryBarrier m = {.sType = VK_STRUCTURE_TYPE_MEMORY_BARRIER, .srcAccessMask = VK_ACCESS_SHADER_WRITE_BIT,
                         .dstAccessMask = access};
    vkCmdPipelineBarrier(b->commands, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, to, 0, 1, &m, 0, NULL, 0, NULL);
}

static void submit(void) {
    batch *b = slot(g.recording);
    if (b->dispatches == 0) return;
    /* Make the results visible to the CPU (waiting for the fence alone does not) and to the next batch, which
     * the GPU may start before this one is done. */
    barrier(b, VK_PIPELINE_STAGE_HOST_BIT | VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT,
            VK_ACCESS_HOST_READ_BIT | VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_SHADER_WRITE_BIT);
    VkSubmitInfo s = {.sType = VK_STRUCTURE_TYPE_SUBMIT_INFO, .commandBufferCount = 1,
                      .pCommandBuffers = &b->commands};
    if (vkEndCommandBuffer(b->commands) != VK_SUCCESS || vkQueueSubmit(g.queue, 1, &s, b->fence) != VK_SUCCESS)
        lost("it takes no commands");
    g.submitted = g.recording;
    report.batches++;
    begin();
}

/* Everything up to batch `number` is submitted and done. */
static void finish(uint64_t number) {
    if (number > g.submitted) {
        submit();
        if (number > g.submitted) return; /* nothing was recorded in it */
    }
    wait_for(number);
}

/* The CPU is about to read or write `s`. */
void sct_gpu_sync(sct_storage *s, bool only_read) {
    buffer *b = (buffer *)s->gpu;
    uint64_t until = only_read ? b->last_write : b->last_use;
    if (until <= g.done) return;
    lock();
    report.waits++;
    finish(until);
    unlock();
}

/* The same tensor on the other device. */
sct_tensor sct_gpu_move(sct_tensor t, int device) {
    buffer *b = (buffer *)t->st->gpu;
    sct_tensor r;
    if (b == NULL) { /* made before there was a GPU, or when its memory was full */
        r = sct_t_new(t->dtype, t->ndim, t->shape, device);
        sct_t_pack(t, sct_t_data(r)); /* waits, if the buffer was used before */
        report.copied += (int64_t)r->st->bytes;
        return r;
    }
    sct_storage *s = sct_t_storage(t->st->bytes, device);
    s->gpu = b;
    s->ptr = t->st->ptr;
    lock();
    b->refs++;
    report.moved += (int64_t)s->bytes;
    unlock();
    return sct_t_over(s, t);
}

/* ---- pipelines ---- */

static VkPipeline pipeline_for(const uint32_t *code, size_t words, int bindings, uint32_t dims, uint32_t fold) {
    pipeline **at = &g.pipelines[((uintptr_t)code >> 4 ^ dims * 31u ^ fold * 7u) % 256];
    for (pipeline *p = *at; p != NULL; p = p->next)
        if (p->code == code && p->dims == dims && p->fold == fold) return p->p;
    VkShaderModuleCreateInfo m = {.sType = VK_STRUCTURE_TYPE_SHADER_MODULE_CREATE_INFO,
                                  .codeSize = words * 4, .pCode = code};
    VkShaderModule module;
    VkPipeline made = VK_NULL_HANDLE;
    if (vkCreateShaderModule(g.device, &m, NULL, &module) == VK_SUCCESS) {
        uint32_t values[2] = {dims, fold};
        VkSpecializationMapEntry entries[2] = {{0, 0, 4}, {1, 4, 4}};
        VkSpecializationInfo special = {2, entries, sizeof values, values};
        VkComputePipelineCreateInfo c = {
            .sType = VK_STRUCTURE_TYPE_COMPUTE_PIPELINE_CREATE_INFO,
            .stage = {.sType = VK_STRUCTURE_TYPE_PIPELINE_SHADER_STAGE_CREATE_INFO,
                      .stage = VK_SHADER_STAGE_COMPUTE_BIT, .module = module, .pName = "main",
                      .pSpecializationInfo = &special},
            .layout = g.layout[bindings]};
        if (vkCreateComputePipelines(g.device, g.cache, 1, &c, NULL, &made) != VK_SUCCESS) made = VK_NULL_HANDLE;
        vkDestroyShaderModule(g.device, module, NULL);
    }
    if (made == VK_NULL_HANDLE) warn("the GPU's driver rejects a kernel, using the CPU for it");
    pipeline *p = (pipeline *)malloc(sizeof *p); /* a failure is remembered as well */
    if (p != NULL) {
        *p = (pipeline){code, dims, fold, made, *at};
        *at = p;
    }
    return made;
}

/* ---- running a kernel ---- */

enum { P_TOTAL, P_BASE, P_COUNT, P_INNER, P_CHUNK, P_CHUNKS, P_DIVIDE, P_SHAPE = 8, P_INPUTS = 16 };
#define PER_INPUT (1 + SCT_MAX_DIMS)
#define PER_SCALAR 4
#define LOCAL 64 /* invocations per workgroup, as in gpu.rs */
#define CHUNK 256

typedef struct call {
    const uint32_t *code;
    size_t words;
    uint32_t dims, fold;
    int inputs;
    buffer *in[MAX_BINDINGS], *out;
    uint32_t params[P_INPUTS + MAX_BINDINGS * (PER_INPUT + PER_SCALAR)];
    uint32_t param_words;
    uint64_t work; /* of one workgroup */
    uint32_t local; /* its invocations */
} call;

static VkDescriptorBufferInfo info_of(const buffer *b) {
    return (VkDescriptorBufferInfo){b->s->buffer, b->offset, b->size};
}

/* The operation enters the batch: a barrier in front of it if it touches what one since the last barrier
 * wrote, or writes what one of them read. */
static void enter(call *c, batch *b, VkPipeline p) {
    b->ops++;
    bool wait = false;
    for (int i = 0; i < c->inputs; i++)
        wait |= c->in[i]->last_use == b->number && c->in[i]->written_at > g.barrier_at;
    if (c->out->last_use == b->number)
        wait |= c->out->written_at > g.barrier_at || c->out->read_at > g.barrier_at;
    if (wait) {
        barrier(b, VK_PIPELINE_STAGE_COMPUTE_SHADER_BIT, VK_ACCESS_SHADER_READ_BIT | VK_ACCESS_SHADER_WRITE_BIT);
        g.barrier_at = b->ops - 1;
        report.barriers++;
    }
    for (int i = 0; i <= c->inputs; i++) {
        buffer *x = i < c->inputs ? c->in[i] : c->out;
        if (x->last_use != b->number) x->read_at = x->written_at = 0;
        x->last_use = b->number;
        if (i < c->inputs) x->read_at = b->ops;
        else x->written_at = b->ops;
    }
    c->out->last_write = b->number;
    vkCmdBindPipeline(b->commands, VK_PIPELINE_BIND_POINT_COMPUTE, p);
}

static bool record(call *c) {
    int bindings = c->inputs + 2;
    VkPipeline p = pipeline_for(c->code, c->words, bindings, c->dims, c->fold);
    if (p == VK_NULL_HANDLE) return false;
    uint32_t total = c->params[P_TOTAL], groups = total / c->local + (total % c->local != 0);
    uint32_t most = g.about.limits.maxComputeWorkGroupCount[0];
    if (PART_WORK / c->work < most) most = PART_WORK > c->work ? (uint32_t)(PART_WORK / c->work) : 1;
    VkDeviceSize bytes = (c->param_words * 4 + g.alignment - 1) / g.alignment * g.alignment;
    for (uint32_t done = 0, n; done < groups; done += n) {
        n = groups - done < most ? groups - done : most;
        batch *b = slot(g.recording);
        bool full = b->dispatches >= BATCH_SETS || b->params_used + bytes > PARAM_BYTES || b->work >= BATCH_WORK ||
                    (done == 0 && b->ops >= BATCH_OPS);
        if (full) {
            submit();
            b = slot(g.recording);
        }
        if (full || done == 0) enter(c, b, p); /* the parts write different items: no barrier between them */
        c->params[P_BASE] = done * c->local;
        memcpy(b->params.map + b->params_used, c->params, c->param_words * 4);
        VkDescriptorSetAllocateInfo a = {.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_ALLOCATE_INFO,
                                         .descriptorPool = b->sets, .descriptorSetCount = 1,
                                         .pSetLayouts = &g.set_layout[bindings]};
        VkDescriptorSet set;
        if (vkAllocateDescriptorSets(g.device, &a, &set) != VK_SUCCESS) lost("no room for descriptors");
        VkDescriptorBufferInfo infos[MAX_BINDINGS + 1];
        infos[0] = (VkDescriptorBufferInfo){b->params.buffer, b->params_used, bytes};
        for (int i = 0; i < c->inputs; i++) infos[1 + i] = info_of(c->in[i]);
        infos[1 + c->inputs] = info_of(c->out);
        VkWriteDescriptorSet w = {.sType = VK_STRUCTURE_TYPE_WRITE_DESCRIPTOR_SET, .dstSet = set,
                                  .descriptorCount = (uint32_t)bindings,
                                  .descriptorType = VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, .pBufferInfo = infos};
        vkUpdateDescriptorSets(g.device, 1, &w, 0, NULL);
        vkCmdBindDescriptorSets(b->commands, VK_PIPELINE_BIND_POINT_COMPUTE, g.layout[bindings], 0, 1, &set, 0,
                                NULL);
        vkCmdDispatch(b->commands, n, 1, 1);
        b->params_used += bytes;
        b->work += n * c->work;
        b->dispatches++;
        report.dispatches++;
    }
    report.operations++;
    return true;
}

/* One operand of the table in the parameters. */
typedef struct operand {
    int64_t offset, stride[SCT_MAX_DIMS + 1];
} operand;

/* The shape and the operands in the parameters, with neighbouring dimensions joined where every operand
 * allows it. False: numbers that do not fit. */
static bool table(call *c, int n, const operand *of, int ndim, const int64_t *shape) {
    int64_t stride[MAX_BINDINGS][SCT_MAX_DIMS], size[SCT_MAX_DIMS];
    int dims = 0;
    for (int d = 0; d < ndim; d++) {
        if (shape[d] == 1) continue;
        bool join = dims > 0;
        for (int i = 0; join && i < n; i++) join = stride[i][dims - 1] == of[i].stride[d] * shape[d];
        if (!join && dims == SCT_MAX_DIMS) return false;
        if (join) size[dims - 1] *= shape[d];
        else size[dims++] = shape[d];
        for (int i = 0; i < n; i++) stride[i][dims - 1] = of[i].stride[d];
    }
    c->dims = (uint32_t)dims;
    for (int d = 0; d < SCT_MAX_DIMS; d++) c->params[P_SHAPE + d] = d < dims ? (uint32_t)size[d] : 1;
    for (int i = 0; i < n; i++) {
        uint32_t *p = &c->params[P_INPUTS + i * PER_INPUT];
        if (of[i].offset > INT32_MAX) return false;
        p[0] = (uint32_t)of[i].offset;
        for (int d = 0; d < SCT_MAX_DIMS; d++) p[1 + d] = d < dims ? (uint32_t)stride[i][d] : 0;
    }
    c->param_words = P_INPUTS + (uint32_t)n * PER_INPUT;
    return true;
}

/* Can a shader use the buffer of `t`, counted in pieces of `unit` bytes? */
static bool fits(sct_tensor t, size_t unit) {
    const buffer *b = (const buffer *)t->st->gpu;
    return b != NULL && b->size <= g.about.limits.maxStorageBufferRange && t->st->bytes / unit <= INT32_MAX;
}

/* The inputs of a kernel, broadcast to `shape`. */
static bool describe(call *c, sct_tensor *in, int ndim, const int64_t *shape) {
    operand of[MAX_BINDINGS] = {{0}};
    for (int i = 0; i < c->inputs; i++) {
        if (!fits(in[i], sct_dtype_size(in[i]->dtype))) return false;
        of[i].offset = in[i]->offset;
        for (int d = ndim - in[i]->ndim, k = 0; d < ndim; d++, k++)
            of[i].stride[d] = in[i]->shape[k] == 1 ? 0 : in[i]->stride[k];
        c->in[i] = (buffer *)in[i]->st->gpu;
    }
    return table(c, c->inputs, of, ndim, shape);
}

static void stays_on_cpu(const char *name) {
    report.on_cpu++;
    for (int i = 0; i < 16; i++) {
        if (report.names[i] == NULL) report.names[i] = name;
        if (strcmp(report.names[i], name) != 0) continue;
        report.times[i]++;
        return;
    }
}

/* The kernels that the runtime itself uses have no shader; the compiler writes these for them. */
static const sct_kernel *with_shader(const sct_kernel *k) {
    if (k->map != NULL) return k;
    bool same = strcmp(k->name, "same") == 0;
    if (!same && strcmp(k->name, "add") != 0) return k;
    return &sct_gpu_kernels[k->out + (same ? 0 : 4)];
}

/* Fold `count` items that are `inner` apart into each item of `out`. */
static bool reduce(call *c, int kind, int64_t outer, int64_t count, int64_t inner, sct_tensor out) {
    int64_t results = outer * inner, all = count;
    sct_tensor made = NULL; /* the results of the last pass, unless it was the only one */
    for (;;) {
        int64_t chunks = (count + CHUNK - 1) / CHUNK;
        if (results * chunks > INT32_MAX) break;
        int64_t shape[] = {results * chunks};
        sct_tensor to = chunks == 1 ? out : sct_t_new(out->dtype, 1, shape, SCT_GPU);
        float divide = chunks == 1 && kind == SCT_MEAN ? (float)all : 1.0f;
        c->params[P_TOTAL] = (uint32_t)(results * chunks);
        c->params[P_COUNT] = (uint32_t)count;
        c->params[P_INNER] = (uint32_t)inner;
        c->params[P_CHUNK] = CHUNK;
        c->params[P_CHUNKS] = (uint32_t)chunks;
        memcpy(&c->params[P_DIVIDE], &divide, 4);
        c->fold = kind <= SCT_MEAN ? 0 : (uint32_t)kind;
        c->work = LOCAL * ITEM_WORK * (uint64_t)(count < CHUNK ? count : CHUNK);
        c->out = (buffer *)to->st->gpu;
        lock();
        bool ok = c->out != NULL && record(c);
        unlock();
        if (made != NULL) sct_drop(&made->hdr);
        made = NULL;
        if (chunks == 1) return ok;
        if (!ok) {
            sct_drop(&to->hdr);
            break;
        }
        /* The next pass folds the pieces: `chunks` neighbours for each result. */
        const sct_kernel *same = &sct_gpu_kernels[out->dtype];
        c->code = same->reduce;
        c->words = same->reduce_words;
        c->inputs = 1;
        if (!describe(c, &to, 1, shape)) {
            sct_drop(&to->hdr);
            break;
        }
        made = to;
        count = chunks;
        inner = 1;
    }
    return false;
}

sct_tensor sct_gpu_kernel(const sct_kernel *k, sct_tensor *in, const double *scalars, int kind, int keep,
                          int64_t axis, int ndim, const int64_t *shape) {
    const sct_kernel *own = with_shader(k);
    call c = {.code = kind < 0 ? own->map : own->reduce, .words = kind < 0 ? own->map_words : own->reduce_words,
              .inputs = k->inputs, .work = LOCAL * ITEM_WORK, .local = LOCAL};
    int64_t n = 1;
    for (int i = 0; i < ndim; i++) n *= shape[i];
    bool ok = c.code != NULL && (!own->int64 || g.int64) && n > 0 && n <= INT32_MAX &&
              k->inputs + 2 <= MAX_BINDINGS && g.layout[k->inputs + 2] != VK_NULL_HANDLE &&
              (kind != SCT_MEAN || k->out == SCT_F32);
    if (!ok || !describe(&c, in, ndim, shape)) {
        if (n > 0) stays_on_cpu(k->name);
        return NULL;
    }
    for (int i = 0; i < k->scalars; i++) {
        float f = (float)scalars[i];
        int32_t w = (int32_t)scalars[i];
        int64_t l = (int64_t)scalars[i];
        memcpy(&c.params[c.param_words], &f, 4);
        memcpy(&c.params[c.param_words + 1], &w, 4);
        memcpy(&c.params[c.param_words + 2], &l, 8); /* little-endian: the lower half first */
        c.param_words += PER_SCALAR;
    }
    int64_t to[SCT_MAX_DIMS];
    int nd = kind < 0 ? ndim : sct_reduced_shape(ndim, shape, keep, (int)axis, to);
    sct_tensor out = sct_t_new(k->out, nd, kind < 0 ? shape : to, SCT_GPU);
    if (kind < 0) {
        c.params[P_TOTAL] = (uint32_t)n;
        c.out = (buffer *)out->st->gpu;
        lock();
        ok = c.out != NULL && record(&c);
        unlock();
    } else {
        int64_t outer = 1, inner = 1, count = axis < 0 ? n : shape[axis];
        for (int i = 0; axis >= 0 && i < axis; i++) outer *= shape[i];
        for (int i = (int)axis + 1; axis >= 0 && i < ndim; i++) inner *= shape[i];
        ok = reduce(&c, kind, outer, count, inner, out);
    }
    if (ok) return out;
    stays_on_cpu(k->name);
    sct_drop(&out->hdr);
    return NULL;
}

/* ---- the other shaders (compiler/scepter-vizier/src/gpu/programs.rs) ---- */

static call program(int which, int inputs) {
    const sct_shader *p = &sct_gpu_shaders[which];
    return (call){.code = p->code, .words = p->words, .inputs = inputs, .work = LOCAL * ITEM_WORK,
                  .local = p->local};
}

/* An operand in 32-bit words: an item of `words` of them, `strides` in items. The last dimension counts through
 * the words of one item (`within` is its stride). */
static operand in_words(int64_t offset, const int64_t *stride, int ndim, int words, int within) {
    operand o = {.offset = offset * words};
    for (int d = 0; d < ndim; d++) o.stride[d] = stride[d] * words;
    o.stride[ndim] = within;
    return o;
}

/* `shape` with that last dimension. Returns the number of words. */
static int64_t shape_in_words(int ndim, const int64_t *shape, int words, int64_t *to) {
    int64_t n = words;
    for (int d = 0; d < ndim; d++) n *= to[d] = shape[d];
    to[ndim] = words;
    return n;
}

static bool run_call(call *c, sct_tensor *in, sct_tensor out, int64_t total) {
    if (c->words == 0 || total > INT32_MAX || g.layout[c->inputs + 2] == VK_NULL_HANDLE) return false;
    for (int i = 0; i < c->inputs; i++) c->in[i] = (buffer *)in[i]->st->gpu;
    c->out = (buffer *)out->st->gpu;
    c->params[P_TOTAL] = (uint32_t)total;
    lock();
    bool ok = record(c);
    unlock();
    return ok;
}

/* How a shader adds words of this type; 0: not at all. */
static uint32_t adds(int dtype) { return dtype == SCT_F32 ? 1 : dtype == SCT_I32 ? 2 : 0; }

static bool place(sct_tensor dst, int64_t at, const int64_t *stride, sct_tensor src, bool add) {
    int words = (int)(sct_dtype_size(src->dtype) / 4);
    int64_t shape[SCT_MAX_DIMS + 1], n = shape_in_words(src->ndim, src->shape, words, shape);
    if (n == 0) return true;
    if (dst->dtype != src->dtype || !fits(src, 4) || !fits(dst, 4) || (add && adds(src->dtype) == 0)) return false;
    call c = program(SCT_PLACE, 1);
    operand of[2] = {in_words(src->offset, src->stride, src->ndim, words, 1), in_words(at, stride, src->ndim, words, 1)};
    c.fold = add ? adds(src->dtype) : 0;
    return table(&c, 2, of, src->ndim + 1, shape) && run_call(&c, &src, dst, n);
}

bool sct_gpu_place(sct_tensor dst, int64_t at, const int64_t *stride, sct_tensor src, bool add) {
    bool ok = place(dst, at, stride, src, add);
    if (!ok) stays_on_cpu(add ? "(add to a part)" : "(write a part)");
    return ok;
}

sct_tensor sct_gpu_copy(sct_tensor t) {
    sct_tensor r = sct_t_new(t->dtype, t->ndim, t->shape, SCT_GPU);
    if (place(r, 0, r->stride, t, false)) return r;
    stays_on_cpu("(copy)");
    sct_drop(&r->hdr);
    return NULL;
}

sct_tensor sct_gpu_gather(sct_tensor a, const int64_t *a_stride, int64_t step, sct_tensor index,
                          const int64_t *i_stride, int ndim, const int64_t *shape) {
    int words = (int)(sct_dtype_size(a->dtype) / 4), wide = (int)(sct_dtype_size(index->dtype) / 4);
    int64_t to[SCT_MAX_DIMS + 1], n = shape_in_words(ndim, shape, words, to);
    if (n == 0) return NULL;
    call c = program(SCT_GATHER, 2);
    operand of[2] = {in_words(a->offset, a_stride, ndim, words, 1), in_words(index->offset, i_stride, ndim, wide, 0)};
    c.params[P_COUNT] = (uint32_t)(step * words);
    sct_tensor in[2] = {a, index};
    if (index->dtype >= SCT_I32 && fits(a, 4) && fits(index, 4) && table(&c, 2, of, ndim + 1, to)) {
        sct_tensor r = sct_t_new(a->dtype, ndim, shape, SCT_GPU);
        if (fits(r, 4) && run_call(&c, in, r, n)) return r;
        sct_drop(&r->hdr);
    }
    stays_on_cpu("(gather)");
    return NULL;
}

bool sct_gpu_scatter(sct_tensor out, const int64_t *o_stride, sct_tensor index, const int64_t *i_stride,
                     sct_tensor v, const int64_t *v_stride, int64_t count, int ndim, const int64_t *shape) {
    int64_t n = count > 0 ? 1 : 0;
    for (int d = 0; d < ndim; d++) n *= shape[d];
    if (n == 0) return true;
    int wide = (int)(sct_dtype_size(index->dtype) / 4);
    call c = program(SCT_SCATTER, 2);
    operand of[3] = {in_words(index->offset, i_stride, ndim, wide, 0), in_words(v->offset, v_stride, ndim, 1, 0),
                     in_words(out->offset, o_stride, ndim, 1, 0)};
    c.fold = adds(out->dtype);
    c.params[P_COUNT] = (uint32_t)count;
    c.params[P_COUNT + 1] = (uint32_t)(i_stride[ndim] * wide);
    c.params[P_COUNT + 2] = (uint32_t)v_stride[ndim];
    c.params[P_COUNT + 3] = (uint32_t)o_stride[ndim];
    sct_tensor in[2] = {index, v};
    c.work *= (uint64_t)count;
    if (c.fold != 0 && v->dtype == out->dtype && index->dtype >= SCT_I32 && count <= LONGEST && fits(index, 4) &&
        fits(v, 4) && fits(out, 4) && table(&c, 3, of, ndim, shape) && run_call(&c, in, out, n))
        return true;
    stays_on_cpu("(scatter)");
    return false;
}

sct_tensor sct_gpu_argmax(sct_tensor a, int axis, int ndim, const int64_t *shape) {
    int64_t n = 1, count = a->shape[axis];
    for (int d = 0; d < ndim; d++) n *= shape[d];
    if (n == 0) return NULL;
    call c = program(SCT_ARGMAX, 1);
    operand of = {.offset = a->offset};
    for (int d = 0, k = 0; d < a->ndim; d++)
        if (d != axis) of.stride[k++] = a->stride[d];
    c.fold = adds(a->dtype);
    c.params[P_COUNT] = (uint32_t)count;
    c.params[P_COUNT + 1] = (uint32_t)a->stride[axis];
    c.work *= (uint64_t)count;
    if (c.fold != 0 && count <= LONGEST && fits(a, 4) && table(&c, 1, &of, ndim, shape)) {
        sct_tensor r = sct_t_new(SCT_I64, ndim, shape, SCT_GPU);
        if (fits(r, 4) && run_call(&c, &a, r, n)) return r;
        sct_drop(&r->hdr);
    }
    stays_on_cpu("(argmax)");
    return NULL;
}

sct_tensor sct_gpu_reduce(int kind, sct_tensor a, int keep, int64_t axis) {
    int64_t k = axis == SCT_ALL ? -1 : axis < 0 ? axis + a->ndim : axis;
    return sct_gpu_kernel(&sct_gpu_kernels[a->dtype], &a, NULL, kind, keep, k, a->ndim, a->shape);
}

sct_tensor sct_gpu_matmul(sct_tensor a, sct_tensor b, const sct_product *p) {
    int64_t items = p->batches * p->m * p->n, tile = sct_gpu_shaders[SCT_PRODUCT].tile;
    if (items == 0 || p->k == 0) return NULL;
    int64_t groups = p->batches * ((p->m + tile - 1) / tile) * ((p->n + tile - 1) / tile);
    call c = program(SCT_PRODUCT, 2);
    operand of[2] = {{.offset = a->offset}, {.offset = b->offset}};
    memcpy(of[0].stride, p->a_step, sizeof p->a_step);
    memcpy(of[1].stride, p->b_step, sizeof p->b_step);
    c.work = (uint64_t)(tile * tile * p->k);
    if (a->dtype == SCT_F32 && fits(a, 4) && fits(b, 4) && table(&c, 2, of, p->batch, p->shape)) {
        int64_t more[] = {p->a_row, p->a_col, p->b_row, p->b_col};
        c.params[P_COUNT] = (uint32_t)p->m;
        c.params[P_COUNT + 1] = (uint32_t)p->k;
        c.params[P_COUNT + 2] = (uint32_t)p->n;
        for (int i = 0; i < 4; i++) c.params[c.param_words++] = (uint32_t)more[i];
        sct_tensor in[2] = {a, b}, r = sct_t_new(SCT_F32, p->ndim, p->shape, SCT_GPU);
        if (fits(r, 4) && run_call(&c, in, r, groups * c.local)) return r;
        sct_drop(&r->hdr);
    }
    stays_on_cpu("matmul");
    return NULL;
}

/* ---- starting and stopping ---- */

static void *open_driver(void) {
#ifdef _WIN32
    HMODULE lib = LoadLibraryA("vulkan-1.dll");
    if (lib == NULL) return NULL;
    FARPROC f = GetProcAddress(lib, "vkGetInstanceProcAddr");
    memcpy(&vkGetInstanceProcAddr, &f, sizeof f);
    return lib;
#else
    void *lib = dlopen("libvulkan.so.1", RTLD_NOW | RTLD_LOCAL);
    if (lib == NULL) return NULL;
    void *f = dlsym(lib, "vkGetInstanceProcAddr");
    memcpy(&vkGetInstanceProcAddr, &f, sizeof f);
    return lib;
#endif
}

/* The kind of memory to use: seen by both sides, and best of all in the GPU's own and cached for the CPU. */
static bool choose_memory(VkPhysicalDevice d, uint32_t *type) {
    VkPhysicalDeviceMemoryProperties m;
    vkGetPhysicalDeviceMemoryProperties(d, &m);
    const VkMemoryPropertyFlags must = VK_MEMORY_PROPERTY_HOST_VISIBLE_BIT | VK_MEMORY_PROPERTY_HOST_COHERENT_BIT;
    int best = -1;
    for (uint32_t i = 0; i < m.memoryTypeCount; i++) {
        VkMemoryPropertyFlags f = m.memoryTypes[i].propertyFlags;
        if ((f & must) != must) continue;
        /* The CPU reads uncached memory a hundred times slower. */
        int score = (f & VK_MEMORY_PROPERTY_HOST_CACHED_BIT ? 2 : 0) +
                    (f & VK_MEMORY_PROPERTY_DEVICE_LOCAL_BIT ? 1 : 0);
        if (score > best) {
            best = score;
            *type = i;
        }
    }
    return best >= 0;
}

static bool usable(VkPhysicalDevice d, uint32_t *family, uint32_t *type, VkPhysicalDeviceProperties *about) {
    VkPhysicalDeviceVulkan12Properties more = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_VULKAN_1_2_PROPERTIES};
    VkPhysicalDeviceProperties2 all = {.sType = VK_STRUCTURE_TYPE_PHYSICAL_DEVICE_PROPERTIES_2, .pNext = &more};
    vkGetPhysicalDeviceProperties2(d, &all);
    *about = all.properties;
    if (about->apiVersion < VK_API_VERSION_1_2 || !more.shaderSignedZeroInfNanPreserveFloat32) return false;
    VkQueueFamilyProperties f[16];
    uint32_t n = 16;
    vkGetPhysicalDeviceQueueFamilyProperties(d, &n, f);
    for (uint32_t i = 0; i < n; i++)
        if (f[i].queueFlags & VK_QUEUE_COMPUTE_BIT) {
            *family = i;
            return choose_memory(d, type);
        }
    return false;
}

/* `SCEPTER_GPU`: "off", the number of a device, or a part of its name. */
static bool wanted(const char *choice, uint32_t number, const char *name) {
    if (choice == NULL || choice[0] == '\0') return true;
    if (choice[0] >= '0' && choice[0] <= '9') return (uint32_t)atoi(choice) == number;
    size_t n = strlen(choice);
    for (; *name != '\0'; name++) {
        size_t i = 0;
        while (i < n && name[i] != '\0' && (name[i] | 32) == (choice[i] | 32)) i++;
        if (i == n) return true;
    }
    return false;
}

static bool choose_device(uint32_t *family) {
    VkPhysicalDevice all[16];
    uint32_t n = 16;
    VkResult r = vkEnumeratePhysicalDevices(g.instance, &n, all);
    if (r != VK_SUCCESS && r != VK_INCOMPLETE) return false;
    const char *choice = getenv("SCEPTER_GPU");
    int best = -1;
    for (uint32_t i = 0; i < n; i++) {
        VkPhysicalDeviceProperties about;
        uint32_t f, type;
        if (!usable(all[i], &f, &type, &about) || !wanted(choice, i, about.deviceName)) continue;
        /* Shared memory is what this back end is made for. A software driver only counts when it is named. */
        VkPhysicalDeviceType t = about.deviceType;
        int score = t == VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU ? 3 : t == VK_PHYSICAL_DEVICE_TYPE_DISCRETE_GPU ? 2 : 1;
        if (t == VK_PHYSICAL_DEVICE_TYPE_CPU) score = choice != NULL && choice[0] != '\0' ? 0 : -1;
        if (score <= best) continue;
        best = score;
        g.physical = all[i];
        g.about = about;
        g.memory_type = type;
        g.unified = t == VK_PHYSICAL_DEVICE_TYPE_INTEGRATED_GPU || t == VK_PHYSICAL_DEVICE_TYPE_CPU;
        *family = f;
    }
    return best >= 0;
}

/* Compiled pipelines are kept between runs, next to the compiler's own cache when there is one. */
/* The folder of compiler/scepter-driver/src/cache.rs. */
static void cache_folder(char *to, size_t size) {
    static const struct {
        const char *name, *below;
    } places[] = {{"SCEPTER_CACHE", ""},
#ifdef _WIN32
                  {"LOCALAPPDATA", "/Scepter/cache"},
#endif
                  {"XDG_CACHE_HOME", "/scepter"},
#ifdef __APPLE__
                  {"HOME", "/Library/Caches/Scepter"},
#endif
                  {"HOME", "/.cache/scepter"}};
    to[0] = 0;
    for (size_t i = 0; i < sizeof places / sizeof *places && to[0] == 0; i++) {
        const char *v = getenv(places[i].name);
        if (v != NULL && v[0] != 0 && strlen(v) + 32 < size) snprintf(to, size, "%s%s", v, places[i].below);
    }
}

static void open_cache(void) {
    char *data = NULL;
    size_t size = 0;
    char id[2 * VK_UUID_SIZE + 1];
    for (size_t i = 0; i < VK_UUID_SIZE; i++) snprintf(id + 2 * i, 3, "%02x", g.about.pipelineCacheUUID[i]);
    char folder[800];
    cache_folder(folder, sizeof folder);
    snprintf(g.cache_file, sizeof g.cache_file, "%s/gpu/%s-%08x.bin", folder, id, g.about.driverVersion);
    FILE *f = fopen(g.cache_file, "rb");
    if (f != NULL) {
        fseek(f, 0, SEEK_END);
        long n = ftell(f);
        rewind(f);
        data = n > 0 ? (char *)malloc((size_t)n) : NULL;
        if (data != NULL) size = fread(data, 1, (size_t)n, f);
        fclose(f);
    }
    /* The driver checks the header and ignores data that is not its own. */
    VkPipelineCacheCreateInfo c = {.sType = VK_STRUCTURE_TYPE_PIPELINE_CACHE_CREATE_INFO, .initialDataSize = size,
                                   .pInitialData = data};
    if (vkCreatePipelineCache(g.device, &c, NULL, &g.cache) != VK_SUCCESS) g.cache = VK_NULL_HANDLE;
    free(data);
}

static void save_cache(void) {
    size_t size = 0;
    if (g.cache == VK_NULL_HANDLE || vkGetPipelineCacheData(g.device, g.cache, &size, NULL) != VK_SUCCESS) return;
    char *data = (char *)malloc(size);
    if (data != NULL && vkGetPipelineCacheData(g.device, g.cache, &size, data) == VK_SUCCESS) {
        /* The folder is there only when `scepter run` made it. Write beside, then rename: another program may
         * do the same. */
        char beside[1100];
        snprintf(beside, sizeof beside, "%s.%p", g.cache_file, (void *)&size);
        FILE *f = fopen(beside, "wb");
        if (f != NULL) {
            bool ok = fwrite(data, 1, size, f) == size;
            ok = fclose(f) == 0 && ok;
            remove(ok ? g.cache_file : beside);
            if (ok && rename(beside, g.cache_file) != 0) remove(beside);
        }
    }
    free(data);
}

static void print_report(void) {
    fflush(stdout);
    fprintf(stderr, "\nGPU: %s (%s memory)\n", g.about.deviceName, g.unified ? "shared" : "its own");
    fprintf(stderr, "  %lld operations in %lld dispatches, %lld batches, %lld barriers\n",
            (long long)report.operations, (long long)report.dispatches, (long long)report.batches,
            (long long)report.barriers);
    fprintf(stderr, "  the CPU waited %lld times\n", (long long)report.waits);
    fprintf(stderr, "  moved between CPU and GPU: %lld bytes without a copy, %lld bytes copied\n",
            (long long)report.moved, (long long)report.copied);
    fprintf(stderr, "  %lld operations stayed on the CPU\n", (long long)report.on_cpu);
    for (int i = 0; i < 16 && report.names[i] != NULL; i++)
        fprintf(stderr, "    %8lld  %.80s\n", (long long)report.times[i], report.names[i]);
}

static void stop(void) {
    if (getenv("SCEPTER_GPU_REPORT") != NULL) print_report();
    vkDeviceWaitIdle(g.device);
    save_cache();
    /* Everything of the device goes with the process; a driver that is torn down while the program ends has
     * been seen to crash on every system. */
}

static bool make_batches(uint32_t family) {
    VkCommandPoolCreateInfo p = {.sType = VK_STRUCTURE_TYPE_COMMAND_POOL_CREATE_INFO, .queueFamilyIndex = family,
                                 .flags = VK_COMMAND_POOL_CREATE_RESET_COMMAND_BUFFER_BIT};
    if (vkCreateCommandPool(g.device, &p, NULL, &g.commands) != VK_SUCCESS) return false;
    for (int i = 0; i < BATCHES; i++) {
        batch *b = &g.batches[i];
        VkCommandBufferAllocateInfo c = {.sType = VK_STRUCTURE_TYPE_COMMAND_BUFFER_ALLOCATE_INFO,
                                         .commandPool = g.commands, .level = VK_COMMAND_BUFFER_LEVEL_PRIMARY,
                                         .commandBufferCount = 1};
        VkFenceCreateInfo f = {.sType = VK_STRUCTURE_TYPE_FENCE_CREATE_INFO};
        VkDescriptorPoolSize size = {VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, BATCH_SETS * MAX_BINDINGS};
        VkDescriptorPoolCreateInfo d = {.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_POOL_CREATE_INFO, .maxSets = BATCH_SETS,
                                        .poolSizeCount = 1, .pPoolSizes = &size};
        if (vkAllocateCommandBuffers(g.device, &c, &b->commands) != VK_SUCCESS ||
            vkCreateFence(g.device, &f, NULL, &b->fence) != VK_SUCCESS ||
            vkCreateDescriptorPool(g.device, &d, NULL, &b->sets) != VK_SUCCESS || !new_slab(&b->params, PARAM_BYTES))
            return false;
    }
    return true;
}

static bool make_layouts(void) {
    uint32_t most = g.about.limits.maxPerStageDescriptorStorageBuffers;
    VkDescriptorSetLayoutBinding bindings[MAX_BINDINGS];
    for (uint32_t i = 0; i < MAX_BINDINGS; i++)
        bindings[i] = (VkDescriptorSetLayoutBinding){i, VK_DESCRIPTOR_TYPE_STORAGE_BUFFER, 1,
                                                     VK_SHADER_STAGE_COMPUTE_BIT, NULL};
    for (uint32_t n = 2; n <= MAX_BINDINGS && n <= most; n++) {
        VkDescriptorSetLayoutCreateInfo s = {.sType = VK_STRUCTURE_TYPE_DESCRIPTOR_SET_LAYOUT_CREATE_INFO,
                                             .bindingCount = n, .pBindings = bindings};
        if (vkCreateDescriptorSetLayout(g.device, &s, NULL, &g.set_layout[n]) != VK_SUCCESS) return false;
        VkPipelineLayoutCreateInfo l = {.sType = VK_STRUCTURE_TYPE_PIPELINE_LAYOUT_CREATE_INFO, .setLayoutCount = 1,
                                        .pSetLayouts = &g.set_layout[n]};
        if (vkCreatePipelineLayout(g.device, &l, NULL, &g.layout[n]) != VK_SUCCESS) return false;
    }
    return true;
}

static bool start(void) {
    const char *choice = getenv("SCEPTER_GPU");
    if (choice != NULL && strcmp(choice, "off") == 0) return false;
    if (open_driver() == NULL || vkGetInstanceProcAddr == NULL) return false;
#define LOAD_GLOBAL(NAME) NAME = (PFN_##NAME)vkGetInstanceProcAddr(NULL, #NAME);
#define LOAD_INSTANCE(NAME) \
    NAME = (PFN_##NAME)vkGetInstanceProcAddr(g.instance, #NAME); \
    if (NAME == NULL) return false;
#define LOAD_DEVICE(NAME) \
    NAME = (PFN_##NAME)vkGetDeviceProcAddr(g.device, #NAME); \
    if (NAME == NULL) return false;
    GLOBAL_FUNCTIONS(LOAD_GLOBAL)
    if (vkCreateInstance == NULL) return false;
    VkApplicationInfo app = {.sType = VK_STRUCTURE_TYPE_APPLICATION_INFO, .pApplicationName = "scepter",
                             .apiVersion = VK_API_VERSION_1_2};
    VkInstanceCreateInfo i = {.sType = VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO, .pApplicationInfo = &app};
    if (vkCreateInstance(&i, NULL, &g.instance) != VK_SUCCESS) return false;
    INSTANCE_FUNCTIONS(LOAD_INSTANCE)
    uint32_t family = 0;
    if (!choose_device(&family)) return false;
    VkPhysicalDeviceFeatures have, use = {0};
    vkGetPhysicalDeviceFeatures(g.physical, &have);
    use.shaderInt64 = have.shaderInt64;
    g.int64 = have.shaderInt64;
    float priority = 1.0f;
    VkDeviceQueueCreateInfo q = {.sType = VK_STRUCTURE_TYPE_DEVICE_QUEUE_CREATE_INFO, .queueFamilyIndex = family,
                                 .queueCount = 1, .pQueuePriorities = &priority};
    VkDeviceCreateInfo d = {.sType = VK_STRUCTURE_TYPE_DEVICE_CREATE_INFO, .queueCreateInfoCount = 1,
                            .pQueueCreateInfos = &q, .pEnabledFeatures = &use};
    if (vkCreateDevice(g.physical, &d, NULL, &g.device) != VK_SUCCESS) return false;
    DEVICE_FUNCTIONS(LOAD_DEVICE)
    vkGetDeviceQueue(g.device, family, 0, &g.queue);
    g.alignment = g.about.limits.minStorageBufferOffsetAlignment;
    if (g.alignment < 16) g.alignment = 16;
    if (!make_layouts() || !make_batches(family)) return false;
    open_cache();
    g.step = 1;
    begin();
    atexit(stop);
    return true;
}

bool sct_gpu_available(void) {
    if (g.state == 0) {
        lock();
        if (g.state == 0) g.state = start() ? 1 : -1;
        unlock();
    }
    return g.state == 1;
}
