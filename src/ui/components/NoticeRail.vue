<script setup lang="ts">
import UpdateNotice from "./UpdateNotice.vue";
</script>

<template>
  <div class="notice-rail">
    <UpdateNotice />
  </div>
</template>

<style scoped>
.notice-rail {
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  min-width: 0;
}
</style>
